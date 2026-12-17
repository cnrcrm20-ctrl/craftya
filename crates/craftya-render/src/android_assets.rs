//! APK içine paketlenmiş oyun asset'lerinin chunk'lı çıkarılması (M8/ANR fix).
//!
//! `android/` gradle projesi `assets/` klasörünü APK'ya koyar (34 MB);
//! AAssetManager ile okuyup `internal_data_path()/assets` altına yazar.
//! `assets_manifest.txt` (repo kök) tüm dosya listesini tutar — AAssetDir
//! alt dizinleri listelemediği için manifest zorunludur.
//!
//! ÇIKARIM OLAY DÖNGÜSÜ İÇİNDE parça parça yapılır (`step(budget)`):
//! uzun blok Android'de ANR ("yanıt vermiyor") tetiklerdi.

use std::ffi::CString;
use std::io::Read;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Çıkarılmış asset kökü — `resolve_assets_root` Android'de bunu kullanır.
pub static ASSETS_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Açılış log dosyası (harici depolama — kullanıcı erişebilsin).
pub static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

const MANIFEST: &str = include_str!("../../../assets_manifest.txt");

/// Log dosyasını hazırla: önce `Android/data/ai.craftya/files/craftya.log`
/// (kullanıcı erişimi), yazılamazsa iç depolama. Yazılabilirlik PROBE edilir.
/// Önceki koşum "çıkış tamam" ile bitmemişse [ÖNCEKİ ÇALIŞMA...] damgası eklenir.
pub fn init_log(app: &android_activity::AndroidApp) {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(e) = app.external_data_path() {
        candidates.push(e);
    }
    if let Some(i) = app.internal_data_path() {
        candidates.push(i);
    }
    for base in candidates {
        let _ = std::fs::create_dir_all(&base);
        let path = base.join("craftya.log");
        // Yazılabilirliği dene (created + append)
        if std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .is_err()
        {
            continue;
        }
        let prev = std::fs::read_to_string(&path).unwrap_or_default();
        let mut content = String::from("=== craftya acilis logu ===\n");
        if !prev.is_empty() && !prev.contains("çıkış tamam") && prev.len() < 16384 {
            content.push_str("[ÖNCEKİ ÇALIŞMA TAMAMLANMADI (crash/ANR)]\n");
            content.push_str(&prev);
        }
        let _ = std::fs::write(&path, content);
        let _ = LOG_PATH.set(path);
        return;
    }
}

/// Kademeli asset çıkarıcı: `begin` hazırlık (dizinler + hazır kontrolü),
/// `step(budget)` her çağrıda en fazla `budget` dosya yazar, `true` = bitti.
pub struct Extractor {
    app: android_activity::AndroidApp,
    lines: Vec<String>,
    idx: usize,
    dest: PathBuf,
    marker: PathBuf,
    ver: String,
    ok: u32,
    fail: u32,
    done: bool,
    last_log_decile: usize,
}

impl Extractor {
    pub fn begin(app: android_activity::AndroidApp) -> Extractor {
        let ver = env!("CARGO_PKG_VERSION").to_string();
        let lines: Vec<String> = MANIFEST
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        let base = app.internal_data_path().unwrap_or_default();
        let dest = base.join("assets");
        let marker = base.join(".assets_ready");
        let mut ex = Extractor {
            app,
            lines,
            idx: 0,
            dest,
            marker,
            ver,
            ok: 0,
            fail: 0,
            done: false,
            last_log_decile: 0,
        };

        // Hazır kontrolü: sürüm eşleşmeli + temel dizinler mevcut olmalı
        if let Ok(old) = std::fs::read_to_string(&ex.marker) {
            if old == ex.ver && ex.dest.join("block").is_dir() && ex.dest.join("sounds").is_dir() {
                let _ = ASSETS_ROOT.set(ex.dest.clone());
                ex.done = true;
                crate::app::platform_log("asset'ler hazır (önceden çıkarılmış)");
                return ex;
            }
        }

        // Benzersiz dizinleri bir kez oluştur (dosya başına create_dir_all yok)
        let mut dirs: Vec<PathBuf> = Vec::new();
        for l in &ex.lines {
            if let Some(p) = std::path::Path::new(l).parent() {
                let d = ex.dest.join(p);
                if !dirs.contains(&d) {
                    dirs.push(d);
                }
            }
        }
        let mut dir_fail = 0u32;
        for d in &dirs {
            if let Err(e) = std::fs::create_dir_all(d) {
                crate::app::platform_log(&format!("mkdir {d:?}: {e}"));
                dir_fail += 1;
            }
        }
        crate::app::platform_log(&format!(
            "asset çıkarma: {} dosya, {} dizin (hata: {dir_fail})",
            ex.lines.len(),
            dirs.len()
        ));
        ex
    }

    /// Bütçe kadar dosya çıkarır; `true` = tüm manifest işlendi.
    pub fn step(&mut self, budget: usize) -> bool {
        if self.done {
            return true;
        }
        let am = self.app.asset_manager();
        let end = (self.idx + budget).min(self.lines.len());
        while self.idx < end {
            let line = &self.lines[self.idx];
            self.idx += 1;
            let out = self.dest.join(line);
            let Ok(cpath) = CString::new(line.as_str()) else {
                continue;
            };
            let Some(mut asset) = am.open(&cpath) else {
                crate::app::platform_log(&format!("APK'da asset yok: {line}"));
                self.fail += 1;
                continue;
            };
            let mut buf = Vec::new();
            if let Err(e) = asset.read_to_end(&mut buf) {
                crate::app::platform_log(&format!("okuma {line}: {e}"));
                self.fail += 1;
                continue;
            }
            if let Err(e) = std::fs::write(&out, &buf) {
                crate::app::platform_log(&format!("yazma {line}: {e}"));
                self.fail += 1;
                continue;
            }
            self.ok += 1;
        }
        // Her %10'da bir ilerleme logu
        let decile = (self.idx * 10) / self.lines.len().max(1);
        if decile > self.last_log_decile {
            self.last_log_decile = decile;
            crate::app::platform_log(&format!(
                "asset çıkarma %{decile} ({} / {})",
                self.idx,
                self.lines.len()
            ));
        }

        if self.idx >= self.lines.len() {
            if self.fail > 0 {
                crate::app::platform_log(&format!(
                    "asset çıkarma: {} hata, {} başarılı",
                    self.fail, self.ok
                ));
            } else {
                if let Err(e) = std::fs::write(&self.marker, &self.ver) {
                    crate::app::platform_log(&format!("marker yazılamadı: {e}"));
                }
                crate::app::platform_log(&format!(
                    "{} asset çıkarıldı → {}",
                    self.ok,
                    self.dest.display()
                ));
            }
            let _ = ASSETS_ROOT.set(self.dest.clone());
            self.done = true;
            true
        } else {
            false
        }
    }
}
