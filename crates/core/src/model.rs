use serde::{Deserialize, Serialize};

/// Що відбувалося на відрізку часу.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// Людина працює у вікні (або сидить на зустрічі).
    Active,
    /// Немає введення довше за поріг.
    Idle,
    /// Екран заблоковано або комп'ютер спить.
    Away,
    /// Запис поставлено на паузу.
    Paused,
}

impl Kind {
    pub fn to_i64(self) -> i64 {
        match self {
            Kind::Active => 0,
            Kind::Idle => 1,
            Kind::Away => 2,
            Kind::Paused => 3,
        }
    }
    pub fn from_i64(v: i64) -> Kind {
        match v {
            1 => Kind::Idle,
            2 => Kind::Away,
            3 => Kind::Paused,
            _ => Kind::Active,
        }
    }
}

/// Чому почався відрізок.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    /// Перемикання на інше вікно (EVENT_SYSTEM_FOREGROUND).
    Switch,
    /// Змінився заголовок того самого вікна (наприклад, вкладка браузера).
    Title,
    /// Технічний поділ: північ, зміна часового поясу.
    Split,
    /// Повернення після неактивності, блокування, сну чи паузи.
    Resume,
}

impl Reason {
    pub fn to_i64(self) -> i64 {
        match self {
            Reason::Switch => 0,
            Reason::Title => 1,
            Reason::Split => 2,
            Reason::Resume => 3,
        }
    }
    pub fn from_i64(v: i64) -> Reason {
        match v {
            1 => Reason::Title,
            2 => Reason::Split,
            3 => Reason::Resume,
            _ => Reason::Switch,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    /// Рядок у БД, якщо відрізок уже записано (наприклад, як відкритий).
    pub id: Option<i64>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub tz_min: i32,
    pub kind: Kind,
    pub reason: Reason,
    pub exe: Option<String>,
    pub title: Option<String>,
}

impl Segment {
    pub fn dur(&self) -> i64 {
        (self.end_ms - self.start_ms).max(0)
    }
}

/// Лічильники введення. Лише кількості: ні кодів клавіш, ні координат.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputCounts {
    pub clicks: u32,
    pub scrolls: u32,
    pub drags: u32,
    pub keys: u32,
    /// Переміщення й зміна розміру вікон (EVENT_SYSTEM_MOVESIZESTART/END).
    pub moves: u32,
}

impl InputCounts {
    pub fn add(&mut self, o: &InputCounts) {
        self.clicks += o.clicks;
        self.scrolls += o.scrolls;
        self.drags += o.drags;
        self.keys += o.keys;
        self.moves += o.moves;
    }
    pub fn is_zero(&self) -> bool {
        *self == InputCounts::default()
    }
}

/// Рядок лічильників за одну хвилину: (номер хвилини UTC, зсув поясу, лічильники).
pub type MinuteInputs = (i64, i32, InputCounts);
