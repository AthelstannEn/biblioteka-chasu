//! Вбудувати в exe іконку програми й опис версії (видно у «Властивостях» файла).
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=resources.rc");
    println!("cargo:rerun-if-changed=../../assets/icons/app.ico");
    let version = env!("CARGO_PKG_VERSION");
    let mut parts: Vec<u32> = version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    parts.resize(4, 0);
    let commas = parts.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(",");
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let icon = manifest.join("../../assets/icons/app.ico").display().to_string().replace('\\', "/");
    let rc = std::fs::read_to_string(manifest.join("resources.rc"))
        .unwrap()
        .replace("@ICON@", &icon)
        .replace("@VER_COMMAS@", &commas)
        .replace("@VER_STR@", version);
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("resources.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().unwrap();
}
