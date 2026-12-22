//! Правила «процес + шаблон заголовка → категорія».
//!
//! Перемагає перше правило, що збіглося. Шаблони підтримують `*` і `?`,
//! регістр не враховується. Процес `@browser` означає будь-який браузер зі списку.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const OTHER: &str = "other";
pub const BROWSER_TOKEN: &str = "@browser";

const BUILTIN: &str = include_str!("../../../config/default-rules.json");

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub icon: String,
}

fn star() -> String {
    "*".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub process: String,
    #[serde(default = "star")]
    pub title: String,
    pub category: String,
    /// Як показувати «програму» в таблицях (наприклад, вкладку браузера як «Google Docs»).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pattern {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Exclusion {
    pub name: String,
    pub patterns: Vec<Pattern>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Meetings {
    #[serde(default)]
    pub processes: Vec<String>,
    #[serde(default)]
    pub browser_titles: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rules {
    pub version: u32,
    pub categories: Vec<Category>,
    #[serde(default)]
    pub browsers: Vec<String>,
    #[serde(default)]
    pub app_names: BTreeMap<String, String>,
    #[serde(default)]
    pub meetings: Meetings,
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub exclusions: Vec<Exclusion>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Match<'a> {
    pub category: &'a str,
    pub app: Option<&'a str>,
    pub rule_index: Option<usize>,
}

impl Rules {
    pub fn builtin() -> Rules {
        serde_json::from_str(BUILTIN).expect("config/default-rules.json має бути коректним")
    }

    /// Читає правила з файлу. Якщо файлу немає, створює його зі стандартних.
    /// Якщо файл зіпсовано, повертає стандартні правила й помилку для журналу,
    /// а сам файл не чіпає.
    pub fn load_or_create(path: &Path) -> (Rules, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Rules>(&text) {
                Ok(r) => (r, None),
                Err(e) => (Rules::builtin(), Some(format!("rules.json: {e}"))),
            },
            Err(_) => {
                let r = Rules::builtin();
                let _ = crate::settings::write_atomic(path, BUILTIN.as_bytes());
                (r, None)
            }
        }
    }

    /// Зберегти правила (кімната). Запис атомарний: збирач ніколи не прочитає півфайлу.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::settings::write_atomic(path, text.as_bytes())
    }

    pub fn is_browser(&self, exe: &str) -> bool {
        self.browsers.iter().any(|b| b.eq_ignore_ascii_case(exe))
    }

    fn process_matches(&self, pat: &str, exe: &str) -> bool {
        pat == "*"
            || pat.is_empty()
            || (pat.eq_ignore_ascii_case(BROWSER_TOKEN) && self.is_browser(exe))
            || glob_match(pat, exe)
    }

    fn title_matches(pat: &str, title: Option<&str>) -> bool {
        if pat == "*" || pat.is_empty() {
            return true;
        }
        title.is_some_and(|t| glob_match(pat, t))
    }

    /// Категорія вікна. Нерозпізнане → «Інше».
    pub fn classify<'a>(&'a self, exe: &str, title: Option<&str>) -> Match<'a> {
        for (i, r) in self.rules.iter().enumerate() {
            if self.process_matches(&r.process, exe) && Self::title_matches(&r.title, title) {
                return Match { category: &r.category, app: r.app.as_deref(), rule_index: Some(i) };
            }
        }
        Match { category: OTHER, app: None, rule_index: None }
    }

    /// Вікна з винятків не записуються зовсім.
    pub fn is_excluded(&self, exe: &str, title: Option<&str>) -> bool {
        self.exclusions.iter().flat_map(|e| e.patterns.iter()).any(|p| {
            if p.process.is_none() && p.title.is_none() {
                return false;
            }
            let proc_ok = p.process.as_deref().is_none_or(|pp| self.process_matches(pp, exe));
            let title_ok = p.title.as_deref().is_none_or(|tp| title.is_some_and(|t| glob_match(tp, t)));
            proc_ok && title_ok
        })
    }

    /// Чи це зустріч (тоді відсутність миші не вважається паузою).
    pub fn is_meeting(&self, exe: &str, title: Option<&str>) -> bool {
        if self.meetings.processes.iter().any(|p| glob_match(p, exe)) {
            return true;
        }
        self.is_browser(exe)
            && title.is_some_and(|t| self.meetings.browser_titles.iter().any(|p| glob_match(p, t)))
    }

    pub fn category(&self, id: &str) -> Option<&Category> {
        self.categories.iter().find(|c| c.id == id)
    }

    /// Назва «програми» для таблиць.
    pub fn app_display(&self, exe: &str, title: Option<&str>) -> String {
        if let Some(app) = self.classify(exe, title).app {
            return app.to_string();
        }
        let lower = exe.to_lowercase();
        if let Some(n) = self.app_names.get(&lower) {
            return n.clone();
        }
        exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe).to_string()
    }
}

/// Шаблон із `*` (будь-що) і `?` (один символ), без урахування регістру.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let t: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob() {
        assert!(glob_match("*Confluence*", "ТЗ Модуль - Confluence - Google Chrome"));
        assert!(glob_match("winword.exe", "WINWORD.EXE"));
        assert!(glob_match("*особисте*", "Нотатки ОСОБИСТЕ.docx"));
        assert!(glob_match("Meet - *", "Meet - abc-defg-hij"));
        assert!(!glob_match("Meet - *", "Google Meet"));
        assert!(glob_match("a?c", "abc"));
        assert!(glob_match("*", ""));
        assert!(!glob_match("*x", "abc"));
    }

    #[test]
    fn builtin_rules_classify() {
        let r = Rules::builtin();
        assert_eq!(r.classify("WINWORD.EXE", Some("ТЗ.docx - Word")).category, "docs");
        let m = r.classify("chrome.exe", Some("Сторінка - Confluence - Google Chrome"));
        assert_eq!((m.category, m.app), ("docs", Some("Confluence")));
        assert_eq!(r.classify("chrome.exe", Some("Новини - Google Chrome")).category, "browser");
        assert_eq!(r.classify("msedge.exe", None).category, "browser");
        assert_eq!(r.classify("mystery.exe", Some("x")).category, OTHER);
        assert_eq!(r.app_display("chrome.exe", Some("Doc - Google Docs - Google Chrome")), "Google Docs");
        assert_eq!(r.app_display("WINWORD.EXE", None), "Word");
        assert_eq!(r.app_display("Mystery.exe", None), "Mystery");
    }

    #[test]
    fn first_rule_wins() {
        let mut r = Rules::builtin();
        r.rules.insert(0, Rule { process: "*".into(), title: "*план*".into(), category: "learning".into(), app: None });
        assert_eq!(r.classify("WINWORD.EXE", Some("план.docx - Word")).category, "learning");
    }

    #[test]
    fn exclusions_and_meetings() {
        let r = Rules::builtin();
        assert!(r.is_excluded("chrome.exe", Some("Приват24 - Google Chrome")));
        assert!(r.is_excluded("KeePass.exe", Some("db.kdbx")));
        assert!(r.is_excluded("msedge.exe", Some("Пошта - [InPrivate] - Microsoft Edge")));
        assert!(!r.is_excluded("WINWORD.EXE", Some("ТЗ.docx")));
        assert!(!r.is_excluded("WINWORD.EXE", None));
        assert!(r.is_meeting("ms-teams.exe", None));
        assert!(r.is_meeting("chrome.exe", Some("Meet - abc-defg-hij - Google Chrome")));
        assert!(!r.is_meeting("chrome.exe", Some("YouTube")));
        assert!(!r.is_meeting("notepad.exe", Some("Meet - notes")));
    }

    #[test]
    fn every_rule_category_exists() {
        let r = Rules::builtin();
        for rule in &r.rules {
            assert!(r.category(&rule.category).is_some(), "немає категорії {}", rule.category);
        }
        assert!(r.category(OTHER).is_some());
    }
}
