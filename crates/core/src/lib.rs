//! Спільна логіка «Бібліотеки часу».
//!
//! Тут немає жодного виклику Windows API: усе, що залежить від системи
//! (час, події вікон, введення), передається ззовні. Тому стан збирача
//! й метрики можна тестувати з підробленим годинником.

pub mod db;
pub mod export;
pub mod metrics;
pub mod model;
pub mod rules;
pub mod settings;
pub mod time;
pub mod tracker;
