//! APK içine paketlenmiş oyun asset'lerinin ilk açılışta çıkarılması (M8).
//!
//! `android/` gradle projesi `assets/` klasörünü APK'ya koyar (34 MB);
//! AAssetManager ile okuyup `internal_data_path()/assets` altına yazar.
//! `assets_manifest.txt` (repo kökü) tüm dosya listesini tutar — AAssetDir
//! alt dizinleri listelemediği için manifest zorunludur.

use std::ffi::CString;
use std::io::Read;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Çıkarılmış asset kökü — `resolve_assets_root` Android'de bunu kullanır.
pub static ASSETS_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Açılış log dosyası (harici depolama — kullanıcı erişebilsin).
pub static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

const MANIFEST: &str = include_str!("../../../assets_manifest.txt");

/// Log dosyasını hazırla: `Android/data/ai.craftya/files/craftya.log`
/// (yedek: iç depolama). Her açılışta tazelenir.
pub fn init_log(app: &android_activity::AndroidApp) {
    let base = app
        .external_data_path()
        .or_else(|| app.internal_data_path());
    if let Some(base) = base {
        let _ = std::fs::create_dir_all(&base);
        let path = base.join("craftya.log");
        let _ = std::fs::write(&path, "=== craftya acilis logu ===\n");
        let _ = LOG_PATH.set(path);
    }
}

pub fn ensure_extracted(app: &android_activity::AndroidApp) {
    let Some(base) = app.internal_data_path() else {
        crate::app::platform_log("internal_data_path yok — asset çıkarılamıyor");
        return;
    };
    let dest = base.join("assets");
    let marker = base.join(".assets_ready");
    let ver = env!("CARGO_PKG_VERSION");

    // Hazır kontrolü: sürüm eşleşmeli + temel dizinler mevcut olmalı
    if let Ok(old) = std::fs::read_to_string(&marker) {
        if old == ver && dest.join("block").is_dir() && dest.join("sounds").is_dir() {
            let _ = ASSETS_ROOT.set(dest);
            crate::app::platform_log("asset'ler hazır (önceden çıkarılmış)");
            return;
        }
    }

    crate::app::platform_log(&format!(
        "asset çıkarma başlıyor ({} dosya)…",
        MANIFEST.lines().filter(|l| !l.trim().is_empty()).count()
    ));
    let am = app.asset_manager();
    let mut ok = 0u32;
    let mut fail = 0u32;
    for line in MANIFEST.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let out = dest.join(line);
        if let Some(parent) = out.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                crate::app::platform_log(&format!("mkdir {parent:?}: {e}"));
                fail += 1;
                continue;
            }
        }
        let Ok(cpath) = CString::new(line) else {
            continue;
        };
        let Some(mut asset) = am.open(&cpath) else {
            crate::app::platform_log(&format!("APK'da asset yok: {line}"));
            fail += 1;
            continue;
        };
        let mut buf = Vec::new();
        if let Err(e) = asset.read_to_end(&mut buf) {
            crate::app::platform_log(&format!("okuma {line}: {e}"));
            fail += 1;
            continue;
        }
        if let Err(e) = std::fs::write(&out, &buf) {
            crate::app::platform_log(&format!("yazma {line}: {e}"));
            fail += 1;
            continue;
        }
        ok += 1;
        if ok % 1000 == 0 {
            crate::app::platform_log(&format!("asset {ok} çıkarıldı…"));
        }
    }

    if fail > 0 {
        crate::app::platform_log(&format!(
            "asset çıkarma BAŞARISIZ — {fail} hata, {ok} başarılı"
        ));
    } else {
        if let Err(e) = std::fs::write(&marker, ver) {
            crate::app::platform_log(&format!("marker yazılamadı: {e}"));
        }
        crate::app::platform_log(&format!(
            "{ok} asset çıkarıldı → {}",
            dest.display()
        ));
    }
    let _ = ASSETS_ROOT.set(dest);
}
