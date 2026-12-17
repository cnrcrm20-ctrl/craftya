//! Craftya mod API'si — native (.so) modlar için stabil C ABI + Rust trait'leri.
//!
//! Temiz oda: bu arayüz Mojang/Fabric kodundan türetilmez. Fabric modları
//! (JAR) metadata olarak yüklenir ve `craftya-mods` yükleyicisi tarafından
//! bu API'ye UYARLANIR (bkz. craftya-mods::resolve).
//!
//! Native mod sembolü: `#[no_mangle] extern "C" fn craftya_mod_init(*const HostApi) -> i32`

use std::os::raw::{c_char, c_void};

/// ABI sürümü — uyuşmazlıkta mod reddedilir.
pub const ABI_VERSION: u32 = 1;

/// Tick geri çağrısı. `user_data` HostApi.user_data ile aynıdır.
pub type TickFn = extern "C" fn(user_data: *mut c_void);

/// Mod başlatma sembolünün tipi.
pub type ModInitFn = extern "C" fn(host: *const HostApi) -> i32;

/// Yükleici (oyun) modlara sunduğu işlev tablosu.
/// Tüm alanlar başlatma anında doldurulur; mod bunları kopyalayıp saklayabilir.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostApi {
    /// `ABI_VERSION` ile eşleşmeli (mod kontrol eder).
    pub abi_version: u32,
    /// Oyunun bağlamı — geri çağrılara geri verilir.
    pub user_data: *mut c_void,
    /// Tick kaydı: oyun her kare/tick'te cb'yi çağırır.
    pub register_tick: extern "C" fn(user_data: *mut c_void, cb: TickFn),
    /// Loglama. Seviye: 0 bilgi, 1 uyarı, 2 hata.
    pub log: extern "C" fn(user_data: *mut c_void, level: u32, msg: *const c_char),
}

/// Modun döndürmesi gereken başarı kodu.
pub const MOD_OK: i32 = 0;

// ── Rust tarafı trait'leri (oyun içi modlar için) ────────────────────────────

/// Modun uyması gereken arayüz (in-process Rust modları).
pub trait Mod: Send {
    fn id(&self) -> &str;
    fn on_init(&mut self, ctx: &mut dyn ModContext) {
        let _ = ctx;
    }
    fn on_tick(&mut self, ctx: &mut dyn ModContext) {
        let _ = ctx;
    }
}

/// Modun gördüğü bağlam.
pub trait ModContext {
    fn log(&self, msg: &str);
    fn register_tick(&mut self, cb: Box<dyn FnMut(&mut dyn ModContext) + Send>);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_version_is_one() {
        assert_eq!(ABI_VERSION, 1);
    }

    #[test]
    fn host_api_is_repr_c() {
        // Boyut/alan düzeni yükleme sözleşmesidir — değişiklik ABI bump gerektirir.
        // repr(C): u32 + pad4 + 3×isize = 32 bayt
        assert_eq!(std::mem::size_of::<HostApi>(), 32);
    }
}
