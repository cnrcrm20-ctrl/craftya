//! Mod keşfi + otomatik uyarlama çözümleyici.
//!
//! "İki SDK'yı birbirine göre uyarlama": bir Fabric JAR'ının metadata'sı ile
//! aynı id'li native gövde (.so) eşleştirilir; bağımlılıklar (fabric-api ailesi,
//! fabricloader, minecraft) ortam bilgisine göre karşılanır ve her karar bir
//! "uyarlama" notuna yazılır.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::fabric::{parse_fabric_jar, FabricMod};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Client,
    Server,
}

#[derive(Clone, Debug)]
pub struct Env {
    pub side: Side,
    pub minecraft: String,
    pub fabric_loader: String,
}

impl Default for Env {
    fn default() -> Self {
        Env {
            side: Side::Client,
            minecraft: "1.20.1".into(),
            fabric_loader: "0.14.21".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Sadece native gövde.
    Native(PathBuf),
    /// Sadece Fabric JAR (metadata).
    FabricJar(PathBuf),
    /// Aynı id'li JAR + native gövde — tam uyarlanmış çift SDK.
    Paired { jar: PathBuf, native: PathBuf },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ready,
    /// Bağımlılık/yan/uyma sorunu — yüklenmez.
    Incompatible,
    /// Java entrypoint var, native gövde yok — JVM köprüsü (M10b) bekler.
    RequiresJvm,
    /// Tarandı ama bu ortamda yüklenmeyecek (ör. sunucu modu客户端'da).
    Skipped,
}

#[derive(Clone, Debug)]
pub struct ModEntry {
    pub id: String,
    pub kind: Kind,
    pub state: State,
    pub fabric: Option<FabricMod>,
    /// Otomatik uyarlama kayıtları ("2 SDK" hikâyesi burada).
    pub adaptations: Vec<String>,
    pub problems: Vec<String>,
}

/// `mods/` dizinini tarar: `*.jar` → Fabric, `*.so|*.dylib|*.dll` → native.
/// Native id'si dosya adından: `lib<id>.so` / `<id>.so`.
pub fn discover(dir: &Path) -> Vec<(String, Kind)> {
    let mut jars: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut natives: BTreeMap<String, PathBuf> = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if name.ends_with(".jar") {
                if let Ok(bytes) = std::fs::read(&p) {
                    if let Ok(m) = parse_fabric_jar(&bytes) {
                        jars.insert(m.id, p.clone());
                    }
                }
            } else if name.ends_with(".so") || name.ends_with(".dylib") || name.ends_with(".dll")
            {
                let stem = p.file_stem().unwrap().to_string_lossy().to_string();
                let id = stem.strip_prefix("lib").unwrap_or(&stem).to_string();
                natives.insert(id, p.clone());
            }
        }
    }

    let mut ids: Vec<String> = jars.keys().cloned().chain(natives.keys().cloned()).collect();
    ids.sort();
    ids.dedup();
    ids.into_iter()
        .map(|id| {
            let kind = match (jars.get(&id), natives.get(&id)) {
                (Some(j), Some(n)) => Kind::Paired {
                    jar: j.clone(),
                    native: n.clone(),
                },
                (Some(j), None) => Kind::FabricJar(j.clone()),
                (None, Some(n)) => Kind::Native(n.clone()),
                (None, None) => unreachable!(),
            };
            (id, kind)
        })
        .collect()
}

/// fabric-api ailesi mi? (bağımlılık karşılamada builtin uyum katmanı)
fn is_fabric_api_family(dep: &str) -> bool {
    dep == "fabric-api" || dep.starts_with("fabric-api-") || dep.starts_with("fabric-")
}

/// Keşif + çözümleme: her mod için durum + uyarlama raporu.
pub fn resolve(raw: Vec<(String, Kind)>, env: &Env) -> Vec<ModEntry> {
    let mut entries = Vec::new();
    // Önce id kümesi (bağımlılık karşılaması için)
    let present: Vec<String> = raw.iter().map(|(id, _)| id.clone()).collect();

    for (id, kind) in raw {
        let mut adaptations = Vec::new();
        let mut problems = Vec::new();
        let mut fabric = None;

        // JAR metadata oku
        if let Kind::FabricJar(ref p) | Kind::Paired { jar: ref p, .. } = kind {
            match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| {
                parse_fabric_jar(&b)
            }) {
                Ok(m) => fabric = Some(m),
                Err(e) => problems.push(format!("metadata: {e}")),
            }
        }

        let mut state = State::Ready;

        // ── Uyarlama kuralları ──
        match kind {
            Kind::Native(_) => {
                adaptations.push("native ABI v1 gövde".into());
            }
            Kind::FabricJar(_) => {
                adaptations.push("fabric metadata → craftya yükleyici".into());
            }
            Kind::Paired { .. } => {
                adaptations.push(
                    "ÇİFT SDK UYARLAMASI: fabric.mod.json + native gövde aynı id ile birleştirildi"
                        .into(),
                );
            }
        }

        if let Some(ref m) = fabric {
            // Yan kontrolü
            let env_ok = match (env.side, m.environment.as_str()) {
                (_, "*") => true,
                (Side::Client, "client") => true,
                (Side::Server, "server") => true,
                _ => false,
            };
            if !env_ok {
                state = State::Skipped;
                problems.push(format!("yan: {} bu ortamda değil", m.environment));
            }

            // Bağımlılıklar
            for (dep, range) in &m.depends {
                let ok = match dep.as_str() {
                    "minecraft" => crate::semver::satisfies(&env.minecraft, range),
                    "fabricloader" => crate::semver::satisfies(&env.fabric_loader, range),
                    "java" => {
                        adaptations.push(format!("java {range} — JVM köprüsü bekliyor"));
                        true // raporlanır ama native gövdeyi engellemez
                    }
                    d if is_fabric_api_family(d) => {
                        adaptations.push(format!("fabric-api ailesi '{d}' → builtin uyum katmanı"));
                        true
                    }
                    d if present.iter().any(|p| p == d) => {
                        adaptations.push(format!("bağımlılık '{d}' pakette bulundu"));
                        true
                    }
                    d if d.starts_with("craftya-") => {
                        adaptations.push(format!("craftya modu '{d}'"));
                        true
                    }
                    d => {
                        problems.push(format!("eksik bağımlılık: {d} {range}"));
                        false
                    }
                };
                if !ok && state == State::Ready {
                    state = State::Incompatible;
                }
            }

            // Entry point'ler
            let has_java_entry = !m.entrypoints.is_empty();
            match (&kind, has_java_entry) {
                (Kind::Paired { .. }, true) => {
                    adaptations.push(
                        "java entrypoint'ler native gövdeye yönlendirildi (uyarlama köprüsü)"
                            .into(),
                    );
                }
                (Kind::FabricJar(_), true) => {
                    if state == State::Ready {
                        state = State::RequiresJvm;
                    }
                    adaptations.push(
                        "java entrypoint tespit edildi → JVM köprüsü (M10b) gerektirir".into(),
                    );
                }
                (Kind::Native(_), _) => {
                    // native gövdede fabric metadata yok — zaten Ready
                }
                (_, false) => {
                    adaptations.push("entrypoints yok → veri/kaynak modu".into());
                }
            }
        }

        if state == State::Incompatible {
            // hatalı mod yüklenmez
        }

        entries.push(ModEntry {
            id,
            kind,
            state,
            fabric,
            adaptations,
            problems,
        });
    }
    entries
}

/// mods/ dizinini tam çözümler.
pub fn load_dir(dir: &Path, env: &Env) -> Vec<ModEntry> {
    resolve(discover(dir), env)
}

/// İnsan-okur rapor.
pub fn report(entries: &[ModEntry]) -> String {
    if entries.is_empty() {
        return "mod bulunamadı (mods/ boş)".into();
    }
    let mut out = format!("{} mod tarandı:\n", entries.len());
    for e in entries {
        let st = match e.state {
            State::Ready => "HAZIR",
            State::Incompatible => "UYUMSUZ",
            State::RequiresJvm => "JVM BEKLİYOR",
            State::Skipped => "ATLANDI",
        };
        out.push_str(&format!("  [{st}] {}\n", e.id));
        for a in &e.adaptations {
            out.push_str(&format!("      ↳ {a}\n"));
        }
        for p in &e.problems {
            out.push_str(&format!("      ✗ {p}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::build_stored_zip;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "craftya-mods-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn write_jar(dir: &Path, id: &str, depends: &str, entrypoints: &str) -> PathBuf {
        let json = format!(
            r#"{{"id":"{id}","name":"{id}","version":"1.0.0","environment":"client","entrypoints":{entrypoints},"depends":{depends}}}"#
        );
        let jar = build_stored_zip(&[("fabric.mod.json", json.as_bytes())]);
        let p = dir.join(format!("{id}.jar"));
        fs::write(&p, jar).unwrap();
        p
    }

    #[test]
    fn paired_sdk_gets_full_adaptation() {
        let dir = temp_dir("pair");
        write_jar(
            &dir,
            "cool",
            r#"{"fabricloader":">=0.14.0","minecraft":"1.20.1","fabric-api":"*"}"#,
            r#"{"main":["com.example.Cool"]}"#,
        );
        fs::write(dir.join("libcool.so"), b"\x7fELF fake").unwrap();

        let entries = load_dir(&dir, &Env::default());
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.state, State::Ready, "sorun: {:?}", e.problems);
        assert!(matches!(e.kind, Kind::Paired { .. }));
        let joined = e.adaptations.join("\n");
        assert!(joined.contains("ÇİFT SDK"), "{joined}");
        assert!(joined.contains("native gövdeye yönlendirildi"), "{joined}");
        assert!(joined.contains("builtin uyum katmanı"), "{joined}");
    }

    #[test]
    fn fabric_only_with_java_entry_requires_jvm() {
        let dir = temp_dir("javaonly");
        write_jar(
            &dir,
            "javamod",
            r#"{"fabricloader":"*","minecraft":"1.20.1"}"#,
            r#"{"main":["com.example.J"]}"#,
        );
        let entries = load_dir(&dir, &Env::default());
        assert_eq!(entries[0].state, State::RequiresJvm);
        assert!(entries[0].adaptations.join(" ").contains("JVM"));
    }

    #[test]
    fn missing_dependency_is_incompatible() {
        let dir = temp_dir("missing");
        write_jar(
            &dir,
            "needy",
            r#"{"fabricloader":"*","minecraft":"1.20.1","other-mod":">=2.0"}"#,
            "{}",
        );
        let entries = load_dir(&dir, &Env::default());
        assert_eq!(entries[0].state, State::Incompatible);
        assert!(entries[0].problems[0].contains("other-mod"));
    }

    #[test]
    fn minecraft_version_mismatch() {
        let dir = temp_dir("mcver");
        write_jar(&dir, "old", r#"{"minecraft":"1.16.5"}"#, "{}");
        let entries = load_dir(&dir, &Env::default());
        assert_eq!(entries[0].state, State::Incompatible);
    }

    #[test]
    fn wrong_side_is_skipped() {
        let dir = temp_dir("side");
        let json = r#"{"id":"srv","version":"1.0.0","environment":"server"}"#;
        let jar = build_stored_zip(&[("fabric.mod.json", json.as_bytes())]);
        fs::write(dir.join("srv.jar"), jar).unwrap();
        let entries = load_dir(&dir, &Env::default());
        assert_eq!(entries[0].state, State::Skipped);
    }

    #[test]
    fn data_only_mod_is_ready() {
        let dir = temp_dir("data");
        write_jar(&dir, "datamod", r#"{"minecraft":"*"}"#, "{}");
        let entries = load_dir(&dir, &Env::default());
        assert_eq!(entries[0].state, State::Ready);
        assert!(entries[0].adaptations.join(" ").contains("veri/kaynak"));
    }

    #[test]
    fn dependency_on_sibling_mod_satisfied() {
        let dir = temp_dir("sibling");
        write_jar(&dir, "lib-a", r#"{"minecraft":"*"}"#, "{}");
        write_jar(
            &dir,
            "user-b",
            r#"{"minecraft":"*","lib-a":"*"}"#,
            "{}",
        );
        let entries = load_dir(&dir, &Env::default());
        let user = entries.iter().find(|e| e.id == "user-b").unwrap();
        assert_eq!(user.state, State::Ready);
        assert!(user.adaptations.join(" ").contains("lib-a"));
    }

    #[test]
    fn empty_dir_report() {
        let dir = temp_dir("empty");
        let entries = load_dir(&dir, &Env::default());
        assert!(entries.is_empty());
        assert!(report(&entries).contains("bulunamadı"));
    }

    #[test]
    fn report_lists_states() {
        let dir = temp_dir("report");
        write_jar(&dir, "okmod", r#"{"minecraft":"*"}"#, "{}");
        let entries = load_dir(&dir, &Env::default());
        let r = report(&entries);
        assert!(r.contains("[HAZIR] okmod"), "{r}");
    }
}
