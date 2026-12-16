//! craftya-mods: Fabric benzeri mod yükleyici.
//!
//! - `zip` + `json` + `fabric`: Fabric JAR metadata'sının clean-room çözümü
//! - `semver`: bağımlılık aralıkları
//! - `resolve`: keşif + OTOMATİK UYARLAMA (çift SDK: jar meta + native gövde,
//!   fabric-api builtin katman, JVM köprüsü raporu)
//! - `native`: dlopen + HostApi (tick/log) — native modlar gerçekten çalışır

pub mod fabric;
pub mod json;
pub mod native;
pub mod resolve;
pub mod semver;
pub mod zip;

pub use fabric::{parse_fabric_jar, parse_fabric_json, FabricMod};
pub use native::{load, LoadedMod};
pub use resolve::{discover, load_dir, report, Env, Kind, ModEntry, Side, State};

use std::path::Path;

/// Tam akış: mods/ dizinini tara, çözümler, native gövdeleri yükle.
/// Fabric JAR'ları metadata + uyarlama raporu olarak eklenir
/// (Java bytecode M10b JVM köprüsüne dek raporlanır).
pub struct ModReport {
    pub entries: Vec<ModEntry>,
    pub loaded: Vec<LoadedMod>,
    pub text: String,
}

pub fn bootstrap(mods_dir: &Path, env: &Env) -> ModReport {
    let entries = load_dir(mods_dir, env);
    let mut loaded = Vec::new();
    for e in &entries {
        if e.state != State::Ready {
            continue;
        }
        if let Kind::Native(ref p) | Kind::Paired { native: ref p, .. } = e.kind {
            match native::load(p) {
                Ok(m) => loaded.push(m),
                Err(err) => eprintln!("[mods] {} yüklenemedi: {err}", e.id),
            }
        }
    }
    let mut text = report(&entries);
    text.push_str(&format!("{} native mod yüklendi\n", loaded.len()));
    ModReport {
        entries,
        loaded,
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_empty_dir() {
        let dir = std::env::temp_dir().join(format!("craftya-bootstrap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rep = bootstrap(&dir, &Env::default());
        assert!(rep.entries.is_empty());
        assert!(rep.loaded.is_empty());
        assert!(rep.text.contains("bulunamadı"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
