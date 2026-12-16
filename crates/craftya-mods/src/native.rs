//! Native mod yükleme — `libloading` ile dlopen + HostApi köprüsü.

use std::ffi::CStr;
use std::os::raw::{c_char, c_void};
use std::path::Path;

use craftya_mod_api::{HostApi, ModInitFn, TickFn, ABI_VERSION, MOD_OK};

/// Yükleme sırasında oluşan köprü durumu (loglar + tick listesi).
#[derive(Default)]
pub struct HostBridge {
    pub logs: Vec<String>,
    pub ticks: Vec<TickFn>,
    user_data: *mut c_void,
}

impl HostBridge {
    fn new() -> Box<HostBridge> {
        Box::new(HostBridge::default())
    }

    /// HostApi üretir; `user_data` bu köprüye (Box = sabit heap adresi) işaret eder.
    fn api(&mut self, abi: u32) -> HostApi {
        let ptr = self as *mut HostBridge as *mut c_void;
        self.user_data = ptr;
        HostApi {
            abi_version: abi,
            user_data: ptr,
            register_tick: register_tick_cb,
            log: log_cb,
        }
    }

    /// Kayıtlı tüm tick geri çağrılarını çalıştır.
    pub fn run_ticks(&self) {
        for cb in &self.ticks {
            cb(self.user_data);
        }
    }

    pub fn tick_count(&self) -> usize {
        self.ticks.len()
    }
}

extern "C" fn register_tick_cb(user_data: *mut c_void, cb: TickFn) {
    if user_data.is_null() {
        return;
    }
    unsafe {
        let bridge = &mut *(user_data as *mut HostBridge);
        bridge.ticks.push(cb);
    }
}

extern "C" fn log_cb(user_data: *mut c_void, level: u32, msg: *const c_char) {
    if user_data.is_null() || msg.is_null() {
        return;
    }
    unsafe {
        let bridge = &mut *(user_data as *mut HostBridge);
        let s = CStr::from_ptr(msg).to_string_lossy().to_string();
        bridge.logs.push(format!("[{level}] {s}"));
    }
}

pub struct LoadedMod {
    /// Kütüphane, semboller süresince açık kalmalı.
    _lib: libloading::Library,
    pub id: String,
    pub bridge: Box<HostBridge>,
}

impl LoadedMod {
    /// Kayıtlı tick'leri çalıştır (oyun döngüsünden çağrılır).
    pub fn tick(&self) {
        self.bridge.run_ticks();
    }

    pub fn logs(&self) -> &[String] {
        &self.bridge.logs
    }
}

/// ABI sürümünü test etmek için dahili yükleme.
fn load_with_abi(path: &Path, abi: u32) -> Result<LoadedMod, String> {
    let lib = unsafe { libloading::Library::new(path) }
        .map_err(|e| format!("dlopen {}: {e}", path.display()))?;
    let init: ModInitFn = unsafe {
        *lib.get::<ModInitFn>(b"craftya_mod_init")
            .map_err(|e| format!("craftya_mod_init sembolü yok: {e}"))?
    };
    let mut bridge = HostBridge::new();
    let api = bridge.api(abi);
    let rc = init(&api as *const HostApi);
    if rc != MOD_OK {
        return Err(format!("init hata kodu {rc}"));
    }
    // user_data bridge'e işaret ediyor; bridge Box ile sabit heap adresinde ✓
    Ok(LoadedMod { _lib: lib, id: String::new(), bridge })
}

/// Native modu yükler ve başlatır.
pub fn load(path: &Path) -> Result<LoadedMod, String> {
    let mut loaded = load_with_abi(path, ABI_VERSION)?;
    loaded.id = path
        .file_stem()
        .map(|s| {
            let s = s.to_string_lossy().to_string();
            s.strip_prefix("lib").unwrap_or(&s).to_string()
        })
        .unwrap_or_default();
    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Workspace hedef dizininde örnek mod .so'su.
    fn example_so() -> PathBuf {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/debug")
            .join("libhello_native_mod.so");
        p
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn dlopen_example_mod_and_tick() {
        let so = example_so();
        assert!(
            so.exists(),
            "örnek mod .so'su yok — workspace test hedefi önce derlenmeli: {}",
            so.display()
        );
        let m = load(&so).expect("yüklenmeli");
        assert_eq!(m.id, "hello_native_mod");
        // init logu
        assert!(
            m.logs().iter().any(|l| l.contains("hello-native-mod baslatildi")),
            "loglar: {:?}",
            m.logs()
        );
        // tick kaydı yapıldı → çalıştır
        assert_eq!(m.bridge.tick_count(), 1);
        m.tick();
        m.tick();
        // sayaç .so içinde arttı — sembol üzerinden doğrula
        let ticks = unsafe {
            let lib = &m._lib;
            let f: libloading::Symbol<extern "C" fn() -> u32> =
                lib.get(b"hello_mod_ticks").unwrap();
            f()
        };
        assert_eq!(ticks, 2);
        // tick cb her seferinde log yazdı → kayıtlar "[seviye] tick" biçiminde
        let logs = m.logs();
        assert!(
            logs.iter().any(|l| l.contains("tick")),
            "tick logu beklenirdi, gelen: {logs:?}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn abi_mismatch_rejected() {
        let so = example_so();
        assert!(so.exists());
        let err = load_with_abi(&so, 99);
        // init ABI kontrolü yapar → hata kodu -2
        assert!(err.is_err(), "ABI uyuşmazlığı reddedilmeli");
    }

    #[test]
    fn missing_file_errors() {
        assert!(load(Path::new("/tmp/craftya-yok-böyle-bir-mod.so")).is_err());
    }
}
