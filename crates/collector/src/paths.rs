use std::path::PathBuf;

/// Де лежать дані. `BCH_DATA_DIR` дозволяє тестам працювати в окремій папці.
#[derive(Clone, Debug)]
pub struct Paths {
    pub db: PathBuf,
    pub settings: PathBuf,
    pub rules: PathBuf,
    #[allow(dead_code)] // журнал пише лише збирач, не chas
    pub log: PathBuf,
}

impl Paths {
    pub fn resolve() -> Paths {
        let dir = std::env::var_os("BCH_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| {
            let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
            base.join("BibliotekaChasu")
        });
        let _ = std::fs::create_dir_all(&dir);
        Paths {
            db: dir.join("data.db"),
            settings: dir.join("settings.json"),
            rules: dir.join("rules.json"),
            log: dir.join("collector.log"),
        }
    }
}
