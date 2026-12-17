//! craftya-render: mesh, kamera, atlas + wgpu pencere uygulaması.

pub mod app;
#[cfg(target_os = "android")]
pub mod android_assets;
pub mod camera;
pub mod hud;
pub mod mesh;
pub mod texture_map;

pub use app::run_app;
