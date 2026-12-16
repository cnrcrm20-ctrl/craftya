//! `fabric.mod.json` çözümleyici — Fabric JAR metadata'sı (clean-room).

use std::collections::BTreeMap;

use crate::json::{self, Value};
use crate::zip::{read_zip, ZipError};

#[derive(Clone, Debug, PartialEq)]
pub struct FabricMod {
    pub id: String,
    pub name: String,
    pub version: String,
    /// "*", "client" veya "server"
    pub environment: String,
    /// entrypoint türü → sınıf adları (Java)
    pub entrypoints: BTreeMap<String, Vec<String>>,
    /// bağımlılık id'si → sürüm aralığı (çoklu aralık boşlukla AND)
    pub depends: BTreeMap<String, String>,
}

fn string_list(v: &Value) -> Vec<String> {
    match v {
        Value::Str(s) => vec![s.clone()],
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect(),
        _ => vec![],
    }
}

/// Zaten parse edilmiş JSON'dan FabricMod üretir.
pub fn parse_fabric_json(v: &Value) -> Result<FabricMod, String> {
    let id = v
        .get_str("id")
        .ok_or("fabric.mod.json: 'id' eksik")?
        .to_string();
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' || c == '.')
    {
        return Err(format!("geçersiz mod id: {id}"));
    }
    let name = v
        .get_str("name")
        .unwrap_or(&id)
        .to_string();
    let version = v
        .get_str("version")
        .unwrap_or("0.0.0")
        .to_string();
    let environment = v
        .get_str("environment")
        .unwrap_or("*")
        .to_string();

    let mut entrypoints = BTreeMap::new();
    if let Some(obj) = v.get("entrypoints").and_then(|e| e.as_object()) {
        for (kind, val) in obj {
            entrypoints.insert(kind.clone(), string_list(val));
        }
    }

    let mut depends = BTreeMap::new();
    if let Some(obj) = v.get("depends").and_then(|e| e.as_object()) {
        for (dep, val) in obj {
            let ranges = string_list(val);
            depends.insert(dep.clone(), ranges.join(" "));
        }
    }

    Ok(FabricMod {
        id,
        name,
        version,
        environment,
        entrypoints,
        depends,
    })
}

/// JAR baytlarından fabric.mod.json okur.
pub fn parse_fabric_jar(jar: &[u8]) -> Result<FabricMod, String> {
    let files = read_zip(jar).map_err(|e: ZipError| e.to_string())?;
    let raw = files
        .get("fabric.mod.json")
        .ok_or("JAR'da fabric.mod.json yok")?;
    let text = std::str::from_utf8(raw).map_err(|_| "fabric.mod.json utf8 değil")?;
    let v = json::parse(text).map_err(|e| e.to_string())?;
    parse_fabric_json(&v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::build_stored_zip;

    const FULL: &str = r#"{
        "schemaVersion": 1,
        "id": "example-mod",
        "name": "Example Mod",
        "version": "2.1.0",
        "environment": "client",
        "entrypoints": {
            "main": ["com.example.ExampleMod"],
            "client": ["com.example.ExampleClient"]
        },
        "depends": {
            "fabricloader": ">=0.14.21",
            "minecraft": "~1.20.1",
            "fabric-api": "*",
            "java": ">=17"
        }
    }"#;

    #[test]
    fn parses_full_metadata() {
        let m = parse_fabric_json(&json::parse(FULL).unwrap()).unwrap();
        assert_eq!(m.id, "example-mod");
        assert_eq!(m.version, "2.1.0");
        assert_eq!(m.environment, "client");
        assert_eq!(m.entrypoints["main"], vec!["com.example.ExampleMod"]);
        assert_eq!(m.entrypoints["client"].len(), 1);
        assert_eq!(m.depends["fabricloader"], ">=0.14.21");
        assert_eq!(m.depends["java"], ">=17");
    }

    #[test]
    fn defaults_when_minimal() {
        let m = parse_fabric_json(&json::parse(r#"{"id":"m1"}"#).unwrap()).unwrap();
        assert_eq!(m.name, "m1");
        assert_eq!(m.version, "0.0.0");
        assert_eq!(m.environment, "*");
        assert!(m.entrypoints.is_empty());
        assert!(m.depends.is_empty());
    }

    #[test]
    fn array_forms_supported() {
        let j = r#"{
            "id": "arr",
            "entrypoints": { "main": ["a.B", "c.D"] },
            "depends": { "minecraft": ["1.20.1", "1.20.2"] }
        }"#;
        let m = parse_fabric_json(&json::parse(j).unwrap()).unwrap();
        assert_eq!(m.entrypoints["main"].len(), 2);
        assert_eq!(m.depends["minecraft"], "1.20.1 1.20.2");
    }

    #[test]
    fn rejects_bad_id() {
        let err = parse_fabric_json(&json::parse(r#"{"id":"BAD ID"}"#).unwrap());
        assert!(err.is_err());
        assert!(parse_fabric_json(&json::parse("{}").unwrap()).is_err());
    }

    #[test]
    fn jar_roundtrip() {
        let jar = build_stored_zip(&[("fabric.mod.json", FULL.as_bytes())]);
        let m = parse_fabric_jar(&jar).unwrap();
        assert_eq!(m.id, "example-mod");
    }

    #[test]
    fn jar_without_metadata_errors() {
        let jar = build_stored_zip(&[("other.txt", b"x")]);
        assert!(parse_fabric_jar(&jar).is_err());
    }
}
