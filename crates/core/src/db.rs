//! SQLite. Збирач пише, кімната читає (WAL дозволяє робити це одночасно).

use crate::model::{InputCounts, Kind, MinuteInputs, Reason, Segment};
use crate::time::MIN;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;

pub use rusqlite::Error as DbError;
pub type DbResult<T> = rusqlite::Result<T>;

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta(
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS apps(
    id  INTEGER PRIMARY KEY,
    exe TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS titles(
    id   INTEGER PRIMARY KEY,
    text TEXT NOT NULL UNIQUE
);
-- Відрізки часу. start/end: UTC мс; tz_min: зсув поясу на момент запису.
-- kind: 0 активно, 1 неактивно, 2 блокування/сон, 3 пауза.
-- reason: 0 перемикання вікна, 1 зміна заголовка, 2 поділ (північ, пояс), 3 повернення.
-- open = 1: відрізок ще триває (end оновлюється з кожним пакетом).
CREATE TABLE IF NOT EXISTS segments(
    id       INTEGER PRIMARY KEY,
    start_ms INTEGER NOT NULL,
    end_ms   INTEGER NOT NULL,
    tz_min   INTEGER NOT NULL,
    kind     INTEGER NOT NULL,
    reason   INTEGER NOT NULL,
    app_id   INTEGER REFERENCES apps(id),
    title_id INTEGER REFERENCES titles(id),
    open     INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS segments_start ON segments(start_ms);
CREATE INDEX IF NOT EXISTS segments_end ON segments(end_ms);
-- Лічильники введення за хвилину. Лише кількості.
CREATE TABLE IF NOT EXISTS input_min(
    minute  INTEGER PRIMARY KEY,
    tz_min  INTEGER NOT NULL,
    clicks  INTEGER NOT NULL DEFAULT 0,
    scrolls INTEGER NOT NULL DEFAULT 0,
    drags   INTEGER NOT NULL DEFAULT 0,
    keys    INTEGER NOT NULL DEFAULT 0,
    moves   INTEGER NOT NULL DEFAULT 0
);
";

pub struct Db {
    conn: Connection,
    apps: HashMap<String, i64>,
}

impl Db {
    /// Для збирача: читання й запис.
    pub fn open_rw(path: &Path) -> DbResult<Db> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_memory() -> DbResult<Db> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> DbResult<Db> {
        // auto_vacuum діє лише до створення першої таблиці.
        conn.execute_batch("PRAGMA auto_vacuum=INCREMENTAL;")?;
        conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
        conn.execute_batch(
            "PRAGMA synchronous=NORMAL;
             PRAGMA cache_size=-512;
             PRAGMA temp_store=MEMORY;
             PRAGMA busy_timeout=5000;",
        )?;
        conn.execute_batch(SCHEMA)?;
        conn.execute(
            "INSERT OR IGNORE INTO meta(key, value) VALUES('schema_version', ?1)",
            params![SCHEMA_VERSION.to_string()],
        )?;
        Ok(Db { conn, apps: HashMap::new() })
    }

    /// Для кімнати й консолі: лише читання.
    pub fn open_ro(path: &Path) -> DbResult<Db> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI,
        )?;
        conn.execute_batch("PRAGMA busy_timeout=5000; PRAGMA cache_size=-2048;")?;
        Ok(Db { conn, apps: HashMap::new() })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Після аварійного завершення: відкриті відрізки закриваються на останній
    /// записаній мітці (end_ms уже містить час останнього пакета).
    pub fn recover_open(&self) -> DbResult<usize> {
        self.conn.execute("UPDATE segments SET open = 0 WHERE open = 1", [])
    }

    /// Один пакет в одній транзакції. Повертає id рядка відкритого відрізка.
    pub fn write_batch(
        &mut self,
        closed: &[Segment],
        open: Option<&Segment>,
        inputs: &[MinuteInputs],
    ) -> DbResult<Option<i64>> {
        let tx = self.conn.unchecked_transaction()?;
        for s in closed {
            upsert_segment(&tx, &mut self.apps, s, false)?;
        }
        let open_id = match open {
            Some(s) => Some(upsert_segment(&tx, &mut self.apps, s, true)?),
            None => None,
        };
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO input_min(minute, tz_min, clicks, scrolls, drags, keys, moves)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(minute) DO UPDATE SET
                   clicks = clicks + excluded.clicks,
                   scrolls = scrolls + excluded.scrolls,
                   drags = drags + excluded.drags,
                   keys = keys + excluded.keys,
                   moves = moves + excluded.moves",
            )?;
            for (minute, tz, c) in inputs {
                if c.is_zero() {
                    continue;
                }
                stmt.execute(params![minute, tz, c.clicks, c.scrolls, c.drags, c.keys, c.moves])?;
            }
        }
        tx.commit()?;
        Ok(open_id)
    }

    /// Відрізки, що перетинають [from, to), за часом початку.
    pub fn segments_overlapping(&self, from_ms: i64, to_ms: i64) -> DbResult<Vec<Segment>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.id, s.start_ms, s.end_ms, s.tz_min, s.kind, s.reason, a.exe, t.text
             FROM segments s
             LEFT JOIN apps a ON a.id = s.app_id
             LEFT JOIN titles t ON t.id = s.title_id
             WHERE s.start_ms < ?2 AND s.end_ms > ?1
             ORDER BY s.start_ms, s.id",
        )?;
        let rows = stmt.query_map(params![from_ms, to_ms], |r| {
            Ok(Segment {
                id: Some(r.get(0)?),
                start_ms: r.get(1)?,
                end_ms: r.get(2)?,
                tz_min: r.get(3)?,
                kind: Kind::from_i64(r.get(4)?),
                reason: Reason::from_i64(r.get(5)?),
                exe: r.get(6)?,
                title: r.get(7)?,
            })
        })?;
        rows.collect()
    }

    /// Лічильники хвилин, що лежать у [from, to).
    pub fn inputs_between(&self, from_ms: i64, to_ms: i64) -> DbResult<Vec<MinuteInputs>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT minute, tz_min, clicks, scrolls, drags, keys, moves FROM input_min
             WHERE minute >= ?1 AND minute < ?2 ORDER BY minute",
        )?;
        let rows = stmt.query_map(params![from_ms.div_euclid(MIN), to_ms.div_euclid(MIN)], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                InputCounts {
                    clicks: r.get(2)?,
                    scrolls: r.get(3)?,
                    drags: r.get(4)?,
                    keys: r.get(5)?,
                    moves: r.get(6)?,
                },
            ))
        })?;
        rows.collect()
    }

    /// Сума активного часу в [from, to) (для віджета).
    pub fn active_ms_between(&self, from_ms: i64, to_ms: i64) -> DbResult<i64> {
        self.conn.query_row(
            "SELECT COALESCE(SUM(MIN(end_ms, ?2) - MAX(start_ms, ?1)), 0) FROM segments
             WHERE kind = 0 AND start_ms < ?2 AND end_ms > ?1",
            params![from_ms, to_ms],
            |r| r.get(0),
        )
    }

    /// Видалити записи за період [from, to). Відрізки на межі обрізаються.
    pub fn delete_range(&mut self, from_ms: i64, to_ms: i64) -> DbResult<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let mut n = tx.execute(
            "DELETE FROM segments WHERE start_ms >= ?1 AND end_ms <= ?2",
            params![from_ms, to_ms],
        )?;
        // Відрізок, що охоплює весь період, розрізаємо на два.
        let spanning: Vec<(i64, i64)> = {
            let mut st = tx.prepare(
                "SELECT id, end_ms FROM segments WHERE start_ms < ?1 AND end_ms > ?2",
            )?;
            let rows = st.query_map(params![from_ms, to_ms], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<DbResult<_>>()?
        };
        for (id, end) in spanning {
            tx.execute(
                "INSERT INTO segments(start_ms, end_ms, tz_min, kind, reason, app_id, title_id, open)
                 SELECT ?2, ?3, tz_min, kind, 2, app_id, title_id, open FROM segments WHERE id = ?1",
                params![id, to_ms, end],
            )?;
            tx.execute("UPDATE segments SET end_ms = ?2, open = 0 WHERE id = ?1", params![id, from_ms])?;
            n += 1;
        }
        n += tx.execute(
            "UPDATE segments SET end_ms = ?1 WHERE start_ms < ?1 AND end_ms > ?1 AND end_ms <= ?2",
            params![from_ms, to_ms],
        )?;
        n += tx.execute(
            "UPDATE segments SET start_ms = ?2 WHERE start_ms >= ?1 AND start_ms < ?2 AND end_ms > ?2",
            params![from_ms, to_ms],
        )?;
        tx.execute(
            "DELETE FROM input_min WHERE minute >= ?1 AND minute < ?2",
            params![from_ms.div_euclid(MIN), to_ms.div_euclid(MIN)],
        )?;
        delete_orphans(&tx)?;
        tx.commit()?;
        self.apps.clear();
        Ok(n)
    }

    /// Автоочищення: усе, що закінчилося раніше за `cutoff_ms`.
    pub fn purge_before(&mut self, cutoff_ms: i64) -> DbResult<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let n = tx.execute("DELETE FROM segments WHERE end_ms < ?1 AND open = 0", params![cutoff_ms])?;
        tx.execute("DELETE FROM input_min WHERE minute < ?1", params![cutoff_ms.div_euclid(MIN)])?;
        delete_orphans(&tx)?;
        tx.commit()?;
        if n > 0 {
            self.apps.clear();
            let _ = self.conn.execute_batch("PRAGMA incremental_vacuum;");
        }
        Ok(n)
    }
}

fn delete_orphans(conn: &Connection) -> DbResult<()> {
    conn.execute_batch(
        "DELETE FROM titles WHERE id NOT IN (SELECT title_id FROM segments WHERE title_id IS NOT NULL);
         DELETE FROM apps WHERE id NOT IN (SELECT app_id FROM segments WHERE app_id IS NOT NULL);",
    )
}

fn app_id(conn: &Connection, cache: &mut HashMap<String, i64>, exe: &str) -> DbResult<i64> {
    let key = exe.to_lowercase();
    if let Some(id) = cache.get(&key) {
        return Ok(*id);
    }
    conn.prepare_cached("INSERT OR IGNORE INTO apps(exe) VALUES(?1)")?.execute(params![key])?;
    let id: i64 = conn
        .prepare_cached("SELECT id FROM apps WHERE exe = ?1")?
        .query_row(params![key], |r| r.get(0))?;
    if cache.len() > 512 {
        cache.clear();
    }
    cache.insert(key, id);
    Ok(id)
}

fn title_id(conn: &Connection, title: &str) -> DbResult<i64> {
    conn.prepare_cached("INSERT OR IGNORE INTO titles(text) VALUES(?1)")?.execute(params![title])?;
    conn.prepare_cached("SELECT id FROM titles WHERE text = ?1")?
        .query_row(params![title], |r| r.get(0))
}

fn upsert_segment(
    conn: &Connection,
    apps: &mut HashMap<String, i64>,
    s: &Segment,
    open: bool,
) -> DbResult<i64> {
    let a = match &s.exe {
        Some(e) => Some(app_id(conn, apps, e)?),
        None => None,
    };
    let t = match &s.title {
        Some(t) => Some(title_id(conn, t)?),
        None => None,
    };
    if let Some(id) = s.id {
        let updated = conn
            .prepare_cached(
                "UPDATE segments SET start_ms=?2, end_ms=?3, tz_min=?4, kind=?5, reason=?6,
                 app_id=?7, title_id=?8, open=?9 WHERE id=?1",
            )?
            .execute(params![id, s.start_ms, s.end_ms, s.tz_min, s.kind.to_i64(), s.reason.to_i64(), a, t, open as i64])?;
        if updated == 1 {
            return Ok(id);
        }
        // Рядок могли видалити (видалення за період) — тоді вставляємо заново.
    }
    conn.prepare_cached(
        "INSERT INTO segments(start_ms, end_ms, tz_min, kind, reason, app_id, title_id, open)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![s.start_ms, s.end_ms, s.tz_min, s.kind.to_i64(), s.reason.to_i64(), a, t, open as i64])?;
    Ok(conn.last_insert_rowid())
}

/// Кількість відкритих відрізків (для тестів і діагностики).
pub fn count_open(db: &Db) -> DbResult<i64> {
    db.conn.query_row("SELECT COUNT(*) FROM segments WHERE open = 1", [], |r| r.get(0))
}

/// Мітка кінця останнього відрізка (для діагностики аварійного завершення).
pub fn last_end(db: &Db) -> DbResult<Option<i64>> {
    db.conn.query_row("SELECT MAX(end_ms) FROM segments", [], |r| r.get(0)).optional().map(Option::flatten)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: i64, end: i64, exe: &str) -> Segment {
        Segment {
            id: None,
            start_ms: start,
            end_ms: end,
            tz_min: 120,
            kind: Kind::Active,
            reason: Reason::Switch,
            exe: Some(exe.into()),
            title: Some(format!("{exe} title")),
        }
    }

    #[test]
    fn open_row_is_updated_then_closed() {
        let mut db = Db::open_memory().unwrap();
        let mut s = seg(0, 15_000, "WINWORD.EXE");
        let id = db.write_batch(&[], Some(&s), &[]).unwrap().unwrap();
        assert_eq!(count_open(&db).unwrap(), 1);
        s.id = Some(id);
        s.end_ms = 30_000;
        let id2 = db.write_batch(&[], Some(&s), &[]).unwrap().unwrap();
        assert_eq!(id, id2);
        s.end_ms = 31_000;
        db.write_batch(&[s.clone()], None, &[]).unwrap();
        assert_eq!(count_open(&db).unwrap(), 0);
        let all = db.segments_overlapping(0, 100_000).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].end_ms, 31_000);
        assert_eq!(all[0].exe.as_deref(), Some("winword.exe"));
    }

    #[test]
    fn inputs_accumulate_per_minute() {
        let mut db = Db::open_memory().unwrap();
        let c = InputCounts { clicks: 2, scrolls: 1, drags: 1, keys: 0, moves: 1 };
        db.write_batch(&[], None, &[(10, 120, c)]).unwrap();
        db.write_batch(&[], None, &[(10, 120, c)]).unwrap();
        let rows = db.inputs_between(10 * MIN, 11 * MIN).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].2.clicks, 4);
        assert_eq!(rows[0].2.moves, 2);
    }

    #[test]
    fn delete_range_trims_edges() {
        let mut db = Db::open_memory().unwrap();
        db.write_batch(
            &[seg(0, 100, "a.exe"), seg(100, 200, "b.exe"), seg(200, 300, "c.exe"), seg(300, 1000, "d.exe")],
            None,
            &[],
        )
        .unwrap();
        db.delete_range(150, 400).unwrap();
        let left: Vec<(i64, i64)> =
            db.segments_overlapping(0, 2000).unwrap().iter().map(|s| (s.start_ms, s.end_ms)).collect();
        assert_eq!(left, vec![(0, 100), (100, 150), (400, 1000)]);
        // Відрізок, що охоплює весь період, ділиться на два.
        db.delete_range(500, 600).unwrap();
        let left: Vec<(i64, i64)> =
            db.segments_overlapping(0, 2000).unwrap().iter().map(|s| (s.start_ms, s.end_ms)).collect();
        assert_eq!(left, vec![(0, 100), (100, 150), (400, 500), (600, 1000)]);
    }

    #[test]
    fn purge_and_active_sum() {
        let mut db = Db::open_memory().unwrap();
        db.write_batch(&[seg(0, 100, "a.exe"), seg(1000, 1500, "b.exe")], None, &[]).unwrap();
        assert_eq!(db.active_ms_between(0, 2000).unwrap(), 600);
        assert_eq!(db.active_ms_between(1200, 2000).unwrap(), 300);
        assert_eq!(db.purge_before(500).unwrap(), 1);
        assert_eq!(db.active_ms_between(0, 2000).unwrap(), 500);
        let apps: i64 = db.conn().query_row("SELECT COUNT(*) FROM apps", [], |r| r.get(0)).unwrap();
        assert_eq!(apps, 1);
    }
}
