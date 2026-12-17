//! Örnek native mod: init'de log yazar, tick kaydeder.
//! Yükleyici testleri bu .so'yu dlopen edip davranışını doğrular.

use std::os::raw::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use craftya_mod_api::{HostApi, TickFn, ABI_VERSION, MOD_OK};

static TICKS: AtomicU32 = AtomicU32::new(0);

/// HostApi Send değil (ham işaretçi) — kasıtlı sarmalama.
struct SendHost(HostApi);
unsafe impl Send for SendHost {}

static HOST: OnceLock<Mutex<SendHost>> = OnceLock::new();

fn host_log(level: u32, msg: &str) {
    if let Some(h) = HOST.get() {
        let Ok(g) = h.lock() else { return };
        if let Ok(c) = std::ffi::CString::new(msg) {
            (g.0.log)(g.0.user_data, level, c.as_ptr());
        }
    }
}

extern "C" fn on_tick(_user_data: *mut c_void) {
    TICKS.fetch_add(1, Ordering::SeqCst);
    host_log(0, "tick");
}

/// Yükleyicinin aradığı sembol.
#[no_mangle]
pub extern "C" fn craftya_mod_init(host: *const HostApi) -> i32 {
    if host.is_null() {
        return -1;
    }
    let h = unsafe { *host };
    if h.abi_version != ABI_VERSION {
        return -2;
    }
    let _ = HOST.set(Mutex::new(SendHost(h)));
    host_log(0, "hello-native-mod baslatildi");
    if let Some(h) = HOST.get() {
        let Ok(g) = h.lock() else { return MOD_OK };
        (g.0.register_tick)(g.0.user_data, on_tick as TickFn);
    }
    MOD_OK
}

/// Test yardımcısı: modun tick sayacı.
#[no_mangle]
pub extern "C" fn hello_mod_ticks() -> u32 {
    TICKS.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::raw::c_char;

    extern "C" fn dummy_tick(_user_data: *mut c_void) {}
    extern "C" fn dummy_register(_user_data: *mut c_void, _cb: TickFn) {}
    extern "C" fn dummy_log(_user_data: *mut c_void, _level: u32, _msg: *const c_char) {}

    #[test]
    fn init_without_host_fails() {
        assert_eq!(craftya_mod_init(std::ptr::null()), -1);
    }

    #[test]
    fn init_with_wrong_abi_fails() {
        // zeroed HostApi geçersiz (fn işaretçileri null olamaz) → dummy fn'lerle kur
        let h = HostApi {
            abi_version: 99,
            user_data: std::ptr::null_mut(),
            register_tick: dummy_register,
            log: dummy_log,
        };
        assert_eq!(craftya_mod_init(&h), -2);
    }
}
