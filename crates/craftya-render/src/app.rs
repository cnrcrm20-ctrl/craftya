//! wgpu + winit pencere uygulaması: dünya mesh'i, atlas + animasyonlu su,
//! uçuş kamerası, kırma/yerleştirme (M6) ve FPS başlığı (M5b).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use craftya_assets::AssetIndex;
use craftya_core::inventory::Inventory;
use craftya_core::raycast::raycast;
use craftya_core::{lod_level_for_distance, Chunk, ChunkManager, ChunkPos, LodLevel, MAX_Y, MIN_Y};
use craftya_worldgen::overworld::Overworld;
use craftya_worldgen::WorldGenerator;
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;
use winit::event::{
    DeviceEvent, ElementState, Event, KeyEvent, MouseButton, MouseScrollDelta, Touch, TouchPhase,
    WindowEvent,
};
use winit::event_loop::{ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowBuilder};

use crate::camera::Camera;
use crate::hud::{text_sprites, text_width, Hud, Rect, RoundedRect, Sprite, Tex};
use crate::mesh::{build_chunk_meshes, ChunkMeshes, Vertex};
use crate::texture_map::{build_atlas, load_strip, uv_rect, Atlas, FaceClass, StripTexture};

/// Hotbar'daki öğeler (blok state id'leri) — 1-9 tuşları.
const HOTBAR_ITEMS: [u16; 9] = [1, 4, 9998, 14, 15, 9997, 9996, 9994, 9995];

/// Açılış zaman damgası (Android log dosyası için).
#[cfg(target_os = "android")]
static LOG_T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// stderr + (Android'de) harici dosya logu. Açılış aşamalarını izler.
pub(crate) fn platform_log(msg: &str) {
    eprintln!("craftya: {msg}");
    #[cfg(target_os = "android")]
    {
        if let Some(path) = crate::android_assets::LOG_PATH.get() {
            let t0 = LOG_T0.get_or_init(Instant::now);
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(f, "[{:7.3}s] {msg}", t0.elapsed().as_secs_f32());
            }
        }
    }
}

/// Yükleme yarıçapı (chunk): (2·16+1)² = 1089 → 1024+ chunk görüş hedefi (M11).
const CHUNK_RADIUS: i32 = 16;
/// Kare başına akış bütçesi (yeni chunk üretimi).
const STREAM_BUDGET: usize = 6;
/// Açılışta senkron doldurulacak chunk sayısı (hızlı ilk görüntü).
const INITIAL_FILL: usize = 49;

// ── Oyuncu fiziği (M12) ─────────────────────────────────────────────────────
/// Göz yüksekliği (ayak → kamera), vanilla 1.62 blok.
const EYE_H: f32 = 1.62;
/// Oyuncu kutusunun yarı genişliği (vanilla 0.3).
const PLAYER_HALF: f32 = 0.3;
/// Oyuncu kutusu yüksekliği (vanilla 1.8).
const PLAYER_HEIGHT: f32 = 1.8;
/// Yerçekimi (vanilla ~0.08 blok/tick² × 400 ≈ 32 m/s²).
const GRAVITY: f32 = 32.0;
/// Zıplama hızı (vanilla zıplama yüksekliği ≈1.25 blok → v=√(2·g·h)≈9).
const JUMP_V: f32 = 9.0;
/// Yürüme hızı (vanilla ~4.317 m/s; dokunmatik için biraz hızlı).
const WALK_SPEED: f32 = 4.6;
/// Tam gün süresi (10 dk — vanilla 20 dk; mobil demo için yarı).
const DAY_LEN: f32 = 600.0;

const SHADER: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    time: f32,
    frames: f32,
    day: f32,
    pad0: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var t_diffuse: texture_2d<f32>;
@group(1) @binding(1) var s_diffuse: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) light: f32,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light: f32,
};

@vertex
fn vs(in: VsIn) -> VsOut {
    var out: VsOut;
    var uv = in.uv;
    // Animasyonlu şerit (su): frames>0 ise kareyi zamana göre kaydır.
    if (u.frames > 0.5) {
        let ticks = floor(u.time * 8.0);
        let frame = ticks - floor(ticks / u.frames) * u.frames;
        uv.y = (frame + uv.y) / u.frames;
    }
    out.clip = u.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = uv;
    out.light = in.light;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(t_diffuse, s_diffuse, in.uv);
    if (c.a < 0.5) { discard; }
    // Gün döngüsü: gündüz tam parlaklık, gece ~%30 (u.day 0.06..1.0).
    let ambient = 0.30 + 0.70 * u.day;
    return vec4<f32>(c.rgb * in.light * ambient, 1.0);
}
"#;

/// Blok seçim çerçevesi — 12 kenar, çizgi topolojisi.
const OUTLINE_SHADER: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    time: f32,
    frames: f32,
    day: f32,
    pad0: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
struct VsIn { @location(0) position: vec3<f32> };
@vertex fn vs(in: VsIn) -> @builtin(position) vec4<f32> {
    return u.view_proj * vec4<f32>(in.position, 1.0);
}
@fragment fn fs() -> @location(0) vec4<f32> {
    return vec4<f32>(0.04, 0.04, 0.05, 1.0);
}
"#;

fn resolve_assets_root() -> String {
    // Android: APK'dan çıkarılan gerçek asset kökü (ilk açılışta)
    #[cfg(target_os = "android")]
    {
        if let Some(p) = crate::android_assets::ASSETS_ROOT.get() {
            return p.to_string_lossy().into_owned();
        }
    }
    for cand in [
        "assets",
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"),
    ] {
        if std::path::Path::new(cand).join("block").is_dir() {
            return cand.to_string();
        }
    }
    "assets".to_string()
}

type World = HashMap<ChunkPos, Chunk>;

/// Blok durumu → katı mı? (hava ve su saydam/katı değil).
fn solid_block(b: u16) -> bool {
    b != 0 && b != 9999
}

/// Dünya koordinatından blok durumu (yüklenmemiş chunk → hava; y < MIN_Y → taş).
fn block_at(world: &World, x: i32, y: i32, z: i32) -> u16 {
    if y < MIN_Y {
        return 1; // dünya tabanı (bedrock yerine güvenli taş)
    }
    if y >= MAX_Y {
        return 0;
    }
    let pos = ChunkPos::new(x.div_euclid(16), z.div_euclid(16));
    match world.get(&pos) {
        Some(c) => c.block(x.rem_euclid(16) as usize, y, z.rem_euclid(16) as usize),
        None => 0,
    }
}

/// AABB içinde katı blok var mı? (kenar teması çarpışma sayılmaz.)
fn hits_solid(world: &World, min: Vec3, max: Vec3) -> bool {
    let (x0, x1) = (min.x.floor() as i32, max.x.floor() as i32);
    let (y0, y1) = (min.y.floor() as i32, max.y.floor() as i32);
    let (z0, z1) = (min.z.floor() as i32, max.z.floor() as i32);
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                if (x as f32) >= max.x || (x + 1) as f32 <= min.x {
                    continue;
                }
                if (y as f32) >= max.y || (y + 1) as f32 <= min.y {
                    continue;
                }
                if (z as f32) >= max.z || (z + 1) as f32 <= min.z {
                    continue;
                }
                if solid_block(block_at(world, x, y, z)) {
                    return true;
                }
            }
        }
    }
    false
}

/// Blok kırma süresi (saniye) — aletsiz, vanilla hissi için yaklaşık değerler.
fn break_seconds(state: u16) -> f32 {
    match state {
        9996 => 0.30,         // yaprak
        9994 => 0.45,         // cam
        4 | 8 | 9998 => 0.75, // toprak / çim / kum
        15 | 9995 => 1.50,    // kalas / tezgah
        9997 => 2.00,         // meşe kütük
        14 => 3.00,           // çakıl taşı
        1 => 3.50,            // taş
        33 => f32::INFINITY,  // bedrock — kırılamaz
        _ => 1.50,
    }
}

/// Chunk başına GPU tamponları (M11: parçacıklı çizim — tüm dünya tek mesh değil).
struct ChunkGpu {
    vb_opaque: wgpu::Buffer,
    ib_opaque: wgpu::Buffer,
    n_opaque: u32,
    vb_water: wgpu::Buffer,
    ib_water: wgpu::Buffer,
    n_water: u32,
    bounds_min_y: f32,
    bounds_max_y: f32,
}

impl ChunkGpu {
    /// wgpu 0 baytlık tamponu reddeder — boş mesh'ler için 4 bayt dolgu.
    fn buf(device: &wgpu::Device, label: &str, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let padded: &[u8] = if bytes.is_empty() { &[0u8; 4] } else { bytes };
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: padded,
            usage,
        })
    }

    fn upload(device: &wgpu::Device, meshes: &ChunkMeshes) -> Self {
        let mut bounds_min_y = f32::INFINITY;
        let mut bounds_max_y = f32::NEG_INFINITY;
        for vertex in meshes
            .opaque
            .vertices
            .iter()
            .chain(meshes.water.vertices.iter())
        {
            bounds_min_y = bounds_min_y.min(vertex.position[1]);
            bounds_max_y = bounds_max_y.max(vertex.position[1]);
        }
        if !bounds_min_y.is_finite() {
            bounds_min_y = MIN_Y as f32;
            bounds_max_y = MAX_Y as f32;
        }
        let vb_opaque = Self::buf(
            device,
            "chunk-vb-opaque",
            bytemuck::cast_slice(&meshes.opaque.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let ib_opaque = Self::buf(
            device,
            "chunk-ib-opaque",
            bytemuck::cast_slice(&meshes.opaque.indices),
            wgpu::BufferUsages::INDEX,
        );
        let vb_water = Self::buf(
            device,
            "chunk-vb-water",
            bytemuck::cast_slice(&meshes.water.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let ib_water = Self::buf(
            device,
            "chunk-ib-water",
            bytemuck::cast_slice(&meshes.water.indices),
            wgpu::BufferUsages::INDEX,
        );
        Self {
            vb_opaque,
            ib_opaque,
            n_opaque: meshes.opaque.indices.len() as u32,
            vb_water,
            ib_water,
            n_water: meshes.water.indices.len() as u32,
            bounds_min_y,
            bounds_max_y,
        }
    }
}

/// AABB/frustum testi (wgpu Z aralığı 0..w). Bir chunk tamamen ekran
/// dışında kalıyorsa GPU draw call'ı göndermeyerek aynı görüntüyü korur.
fn chunk_in_frustum(vp: Mat4, pos: ChunkPos, min_y: f32, max_y: f32) -> bool {
    let min = Vec3::new(pos.0 as f32 * 16.0, min_y, pos.1 as f32 * 16.0);
    let max = min + Vec3::new(16.0, max_y - min_y, 16.0);
    let x = vp.x_axis;
    let y = vp.y_axis;
    let z = vp.z_axis;
    let w = vp.w_axis;
    let row0 = Vec4::new(x.x, y.x, z.x, w.x);
    let row1 = Vec4::new(x.y, y.y, z.y, w.y);
    let row2 = Vec4::new(x.z, y.z, z.z, w.z);
    let row3 = Vec4::new(x.w, y.w, z.w, w.w);
    let planes = [
        row3 + row0,
        row3 - row0,
        row3 + row1,
        row3 - row1,
        row2,
        row3 - row2,
    ];
    for plane in planes {
        let p = Vec4::new(
            if plane.x >= 0.0 { max.x } else { min.x },
            if plane.y >= 0.0 { max.y } else { min.y },
            if plane.z >= 0.0 { max.z } else { min.z },
            1.0,
        );
        if plane.dot(p) < 0.0 {
            return false;
        }
    }
    true
}

struct State {
    window: Arc<Window>,
    screen: AppScreen,
    cursor_pos: (f64, f64),
    menu_press: Option<(u64, f64, f64)>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,
    pipeline_opaque: wgpu::RenderPipeline,
    pipeline_water: wgpu::RenderPipeline,
    /// Chunk başına GPU mesh'leri (M11 akışı).
    chunk_gpu: HashMap<ChunkPos, ChunkGpu>,
    /// Oyuncu merkezli yükleme/boşaltma (M11).
    manager: ChunkManager,
    /// Dünya üretici (akış için saklanır).
    gen: Overworld,
    uniform_opaque: wgpu::Buffer,
    uniform_opaque_bg: wgpu::BindGroup,
    uniform_water: wgpu::Buffer,
    uniform_water_bg: wgpu::BindGroup,
    atlas_bg: wgpu::BindGroup,
    water_bg: wgpu::BindGroup,
    camera: Camera,
    world: World,
    atlas: Atlas,
    inventory: Inventory,
    keys: HashSet_,
    grabbed: bool,
    last: Instant,
    started: Instant,
    fps_frames: u32,
    fps_last: Instant,
    /// Su şeridi kare sayısı (animasyon için; 0 = animasyon yok).
    water_frame_count: u32,
    /// Dokunmatik girdi (M8b).
    touch: TouchState,
    /// Gömülü 2D HUD (M8c): splash, hotbar, butonlar, FPS metni.
    hud: Hud,
    /// Son FPS değeri (HUD metni için).
    fps_value: u32,
    /// İlk kare loglandı mı (tek seferlik).
    logged_first_frame: bool,
    /// Ardışık render hatası sayacı (log throttling + kurtarma).
    render_errors: u32,
    // ── Oyuncu fiziği (M12) ──
    /// Dikey hız (blok/saniye).
    vel_y: f32,
    /// Zemin teması.
    on_ground: bool,
    /// Son zemin çıkışından beri ulaşılan en yüksek ayak hizası (düşme hasarı).
    peak_feet: f32,
    /// Can (0–20; 10 kalp).
    health: u8,
    /// Ölü ekranı aktif mi.
    dead: bool,
    /// Spawn noktası.
    spawn: Vec3,
    // ── Kırma / nişan ──
    /// Bakılan blok (her kare hesaplanır; seçim çerçevesi + kırma hedefi).
    aim: Option<(i32, i32, i32)>,
    /// Kırma hedefi (basılı tutma değişince sıfırlanır).
    break_target: Option<(i32, i32, i32)>,
    /// Kırma ilerlemesi 0..1.
    break_progress: f32,
    /// Sol fare tuşu basılı mı.
    mouse_break: bool,
    // ── Gün döngüsü ──
    /// Gün saati (0..DAY_LEN).
    time_of_day: f32,
    /// Ortam ışığı 0.06 (gece) .. 1.0 (gündüz).
    day_factor: f32,
    // ── Blok seçim çerçevesi ──
    outline_pipeline: wgpu::RenderPipeline,
    outline_buf: wgpu::Buffer,
}

/// Tuş seti (std HashSet yerine yer tutucu — sadece contains/insert/remove).
type HashSet_ = std::collections::HashSet<KeyCode>;

/// Dokunmatik girdi durumu (M8b): çok-parmaklı — arama, yüzen joystick, butonlar.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AppScreen {
    MainMenu,
    Multiplayer,
    Settings,
    Game,
}

#[derive(Default)]
struct TouchState {
    /// Bakış sürükleme: (id, son x, son y) — mantıksal koordinat.
    look: Option<(u64, f64, f64)>,
    /// Yüzen joystick: (id, başlangıç x/y, son x/y).
    dpad: Option<(u64, f64, f64, f64, f64)>,
    /// Basılı buton id'leri (dokunma süresince).
    jump_id: Option<u64>,
    break_id: Option<u64>,
    place_id: Option<u64>,
    /// Dokunmatik giriş görüldü → dokunmatik UI gösterilsin.
    seen: bool,
}

fn menu_panel(w: f32, h: f32) -> Rect {
    let panel_w = (w * 0.42).min(500.0).max(220.0).min((w - 32.0).max(180.0));
    let panel_h = (h * 0.72).min(680.0).max(240.0).min((h - 32.0).max(180.0));
    let margin = (w * 0.04).clamp(16.0, 48.0);
    Rect {
        x: w - panel_w - margin,
        y: (h - panel_h) * 0.5,
        w: panel_w,
        h: panel_h,
        rgba: [0.07, 0.085, 0.13, 0.72],
    }
}

fn menu_button_rect(w: f32, h: f32, index: usize) -> Rect {
    let panel = menu_panel(w, h);
    let inset = (panel.w * 0.09).clamp(18.0, 32.0);
    let button_h = ((panel.h - 80.0) * 0.18).clamp(42.0, 64.0);
    let gap = (button_h * 0.22).max(10.0);
    Rect {
        x: panel.x + inset,
        y: panel.y + panel.h * 0.30 + index as f32 * (button_h + gap),
        w: panel.w - inset * 2.0,
        h: button_h,
        rgba: [1.0; 4],
    }
}

fn menu_back_rect(w: f32, h: f32) -> Rect {
    let panel = menu_panel(w, h);
    let inset = (panel.w * 0.09).clamp(18.0, 32.0);
    Rect {
        x: panel.x + inset,
        y: panel.y + panel.h - 60.0,
        w: panel.w - inset * 2.0,
        h: 42.0,
        rgba: [1.0; 4],
    }
}

fn menu_slider_rect(w: f32, h: f32) -> Rect {
    let panel = menu_panel(w, h);
    Rect {
        x: panel.x + 30.0,
        y: panel.y + panel.h * 0.52,
        w: panel.w - 60.0,
        h: 14.0,
        rgba: [1.0; 4],
    }
}

fn contains(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.x && x <= rect.x + rect.w && y >= rect.y && y <= rect.y + rect.h
}

fn draw_rounded_rect(
    rounded: &mut Vec<RoundedRect>,
    rect: Rect,
    radius: f32,
    top: [f32; 4],
    bottom: [f32; 4],
) {
    rounded.push(RoundedRect {
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
        radius,
        top,
        bottom,
    });
}

fn draw_menu_button(
    rounded: &mut Vec<RoundedRect>,
    sprites: &mut Vec<Sprite>,
    rect: Rect,
    label: &str,
    primary: bool,
    hovered: bool,
) {
    let border = if primary || hovered {
        [0.48, 0.64, 0.98, 0.52]
    } else {
        [0.60, 0.69, 0.87, 0.20]
    };
    draw_rounded_rect(
        rounded,
        Rect {
            x: rect.x - 1.0,
            y: rect.y - 1.0,
            w: rect.w + 2.0,
            h: rect.h + 2.0,
            rgba: [1.0; 4],
        },
        (rect.h * 0.25).min(16.0),
        border,
        border,
    );
    let (top, bottom) = if primary {
        ([0.20, 0.34, 0.64, 0.98], [0.11, 0.19, 0.39, 0.98])
    } else if hovered {
        ([0.19, 0.23, 0.34, 0.98], [0.11, 0.14, 0.23, 0.98])
    } else {
        ([0.045, 0.060, 0.095, 0.96], [0.025, 0.035, 0.060, 0.96])
    };
    draw_rounded_rect(rounded, rect, (rect.h * 0.23).min(14.0), top, bottom);
    draw_rounded_rect(
        rounded,
        Rect {
            x: rect.x + 12.0,
            y: rect.y + 2.0,
            w: (rect.w - 24.0).max(1.0),
            h: 1.5,
            rgba: [1.0; 4],
        },
        0.75,
        [0.88, 0.93, 1.0, 0.20],
        [0.88, 0.93, 1.0, 0.20],
    );
    let size = (rect.h * 0.31)
        .clamp(15.0, 22.0)
        .min(((rect.w - 20.0).max(1.0)) / label.chars().count().max(1) as f32)
        .max(10.0);
    text_sprites(
        label,
        rect.x + (rect.w - text_width(label, size)) * 0.5,
        rect.y + (rect.h - size) * 0.5,
        size,
        [0.93, 0.95, 1.0, 1.0],
        sprites,
    );
}

fn create_depth(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24Plus,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// Satır padding'li (256) doku yüklemesi.
fn padded_upload_bytes(rgba: &[u8], width: u32, height: u32) -> (Vec<u8>, u32) {
    let stride = ((width * 4 + 255) / 256) * 256;
    let mut padded = vec![0u8; (stride * height) as usize];
    for y in 0..height {
        let src = (y * width * 4) as usize;
        let dst = (y * stride) as usize;
        let row = (width * 4) as usize;
        padded[dst..dst + row].copy_from_slice(&rgba[src..src + row]);
    }
    (padded, stride)
}

fn write_uniform(
    queue: &wgpu::Queue,
    buf: &wgpu::Buffer,
    vp: Mat4,
    time: f32,
    frames: f32,
    day: f32,
) {
    let mut data = [0f32; 20];
    data[..16].copy_from_slice(&vp.to_cols_array());
    data[16] = time;
    data[17] = frames;
    data[18] = day;
    queue.write_buffer(buf, 0, bytemuck::cast_slice(&data));
}

impl State {
    async fn new(
        window: Arc<Window>,
        atlas: Atlas,
        strip: &StripTexture,
        assets: &AssetIndex,
    ) -> Result<State, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("surface: {e}"))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .ok_or_else(|| "GPU adapter bulunamadı".to_string())?;
        platform_log(&format!("gpu adapter: {}", adapter.get_info().name));
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: None,
                    required_features: wgpu::Features::empty(),
                    // Android'de adapter limitleri düşük olabilir (GL) — adapter'ı iste
                    required_limits: adapter.limits(),
                },
                None,
            )
            .await
            .map_err(|e| format!("device: {e}"))?;
        platform_log("gpu device hazır");

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);
        let depth_view = create_depth(&device, config.width, config.height);

        // ── Uniform düzeni ──
        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("uniform-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                // VERTEX (view_proj) + FRAGMENT (gün ambient'i)
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let make_uniform = |label: &str| {
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 80, // mat4 (64) + time + frames + padding
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &uniform_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buf,
                        offset: 0,
                        size: None,
                    }),
                }],
            });
            (buf, bg)
        };
        let (uniform_opaque, uniform_opaque_bg) = make_uniform("uniform-opaque");
        let (uniform_water, uniform_water_bg) = make_uniform("uniform-water");

        // ── Atlas dokusu ──
        let texture_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let make_texture = |device: &wgpu::Device,
                           queue: &wgpu::Queue,
                           label: &str,
                           rgba: &[u8],
                           w: u32,
                           h: u32|
         -> (wgpu::TextureView, wgpu::Sampler) {
            let (padded, stride) = padded_upload_bytes(rgba, w, h);
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &padded,
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            let view = tex.create_view(&Default::default());
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Nearest,
                mipmap_filter: wgpu::FilterMode::Nearest,
                ..Default::default()
            });
            (view, sampler)
        };
        let (atlas_view, atlas_sampler) =
            make_texture(&device, &queue, "atlas", &atlas.rgba, atlas.width, atlas.height);
        let (water_view, water_sampler) = make_texture(
            &device,
            &queue,
            "water-strip",
            &strip.rgba,
            strip.width,
            strip.height,
        );
        let atlas_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atlas-bg"),
            layout: &texture_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&atlas_sampler),
                },
            ],
        });
        let water_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water-bg"),
            layout: &texture_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&water_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&water_sampler),
                },
            ],
        });

        // ── Pipeline (opak + su) ──
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pipeline-layout"),
            bind_group_layouts: &[&uniform_bgl, &texture_bgl],
            push_constant_ranges: &[],
        });
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32],
        };
        let make_pipeline = |label: &str, blend: Option<wgpu::BlendState>, depth_write: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: "vs",
                    buffers: &[vertex_layout.clone()],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: "fs",
                    targets: &[Some(wgpu::ColorTargetState {
                        format: config.format,
                        blend: Some(blend.unwrap_or(wgpu::BlendState::REPLACE)),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    unclipped_depth: false,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    conservative: false,
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth24Plus,
                    depth_write_enabled: depth_write,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: 1,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
            })
        };
        let pipeline_opaque = make_pipeline("opaque", None, true);
        let pipeline_water = make_pipeline(
            "water",
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            }),
            false, // su derinlik yazmaz — saydamlık korunur
        );

        // ── Blok seçim çerçevesi (çizgi topolojisi, derinlik yazmasız) ──
        let outline_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("outline-shader"),
            source: wgpu::ShaderSource::Wgsl(OUTLINE_SHADER.into()),
        });
        let outline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("outline-pl"),
            bind_group_layouts: &[&uniform_bgl],
            push_constant_ranges: &[],
        });
        let outline_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("outline"),
            layout: Some(&outline_layout),
            vertex: wgpu::VertexState {
                module: &outline_shader,
                entry_point: "vs",
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 12, // vec3
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &outline_shader,
                entry_point: "fs",
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                // Çizgilerin blok yüzeyine gömülmesini engelle
                bias: wgpu::DepthBiasState {
                    constant: -2,
                    slope_scale: -2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
        });
        let outline_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("outline-buf"),
            size: 24 * 12, // 12 kenar × 2 uç × vec3
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Outline, her karede yazılan uniform_opaque_bg'yi paylaşır (aynı vp,
        // aynı bind group layout — ayrı uniform gerekmez).

        // ── Chunk akışı (M11): hızlı başlangıç doldurması ──
        // Kamera (0,90,40) → merkez chunk (0,2).
        let mut manager = ChunkManager::new(CHUNK_RADIUS, STREAM_BUDGET);
        manager.set_center(0.0, 40.0);
        let gen = Overworld::new(42);
        let mut world = World::new();
        let mut chunk_gpu: HashMap<ChunkPos, ChunkGpu> = HashMap::new();
        let mut filled = 0usize;
        while filled < INITIAL_FILL {
            let batch = manager.pending();
            if batch.is_empty() {
                break;
            }
            for pos in batch {
                let chunk = gen.generate(pos);
                let meshes = build_chunk_meshes(&chunk, &atlas);
                chunk_gpu.insert(pos, ChunkGpu::upload(&device, &meshes));
                world.insert(pos, chunk);
                manager.mark_loaded(pos);
                filled += 1;
            }
        }

        // Hotbar'ı doldur
        let mut inventory = Inventory::new();
        for (i, &item) in HOTBAR_ITEMS.iter().enumerate() {
            inventory.slots[i] = Some(craftya_core::inventory::ItemStack::new(item, 64));
        }

        // HUD — device/queue State'e taşınmadan önce (atlas dokusunu paylaşır)
        let hud = Hud::new(&device, &queue, format, assets, &atlas_view, &atlas_sampler)?;
        platform_log("hud hazır — state kuruluyor");

        // Spawn: arazi yüzeyinin biraz üstünde (0, 40) — düşme hasarı yok.
        let spawn = Vec3::new(0.0, gen.height_at(0, 40) as f32 + 1.5 + EYE_H, 40.0);
        platform_log(&format!("spawn: y={:.1}", spawn.y));

        Ok(State {
            window,
            screen: AppScreen::MainMenu,
            cursor_pos: (0.0, 0.0),
            menu_press: None,
            surface,
            device,
            queue,
            config,
            depth_view,
            pipeline_opaque,
            pipeline_water,
            chunk_gpu,
            manager,
            gen,
            uniform_opaque,
            uniform_opaque_bg,
            uniform_water,
            uniform_water_bg,
            atlas_bg,
            water_bg,
            camera: Camera::new(spawn),
            world,
            atlas,
            inventory,
            keys: HashSet_::new(),
            grabbed: false,
            last: Instant::now(),
            started: Instant::now(),
            fps_frames: 0,
            fps_last: Instant::now(),
            water_frame_count: 0,
            touch: TouchState::default(),
            hud,
            fps_value: 0,
            logged_first_frame: false,
            render_errors: 0,
            vel_y: 0.0,
            on_ground: false,
            peak_feet: spawn.y - EYE_H,
            health: 20,
            dead: false,
            spawn,
            aim: None,
            break_target: None,
            break_progress: 0.0,
            mouse_break: false,
            time_of_day: DAY_LEN * 0.25, // sabah 06:00'da başla
            day_factor: 1.0,
            outline_pipeline,
            outline_buf,
        })
    }

    /// Render hatası: logla + yüzeyi yeniden yapılandırarak kurtarmayı dene.
    fn on_render_error(&mut self, e: &str) {
        self.render_errors += 1;
        if self.render_errors <= 3 || self.render_errors % 240 == 0 {
            platform_log(&format!("render hatası (#{}): {e}", self.render_errors));
        }
        if self.render_errors <= 3 {
            let isz = self.window.inner_size();
            if isz.width > 0 && isz.height > 0 {
                self.resize(isz.width, isz.height);
            }
        }
    }

    fn menu_action_at(&mut self, x: f32, y: f32, w: f32, h: f32) {
        match self.screen {
            AppScreen::MainMenu => {
                if contains(menu_button_rect(w, h, 0), x, y) {
                    self.screen = AppScreen::Game;
                    self.last = Instant::now();
                    self.keys.clear();
                } else if contains(menu_button_rect(w, h, 1), x, y) {
                    self.screen = AppScreen::Multiplayer;
                } else if contains(menu_button_rect(w, h, 2), x, y) {
                    self.screen = AppScreen::Settings;
                }
            }
            AppScreen::Settings => {
                if contains(menu_back_rect(w, h), x, y) {
                    self.screen = AppScreen::MainMenu;
                } else {
                    let slider = menu_slider_rect(w, h);
                    if contains(slider, x, y) {
                        let t = ((x - slider.x) / slider.w).clamp(0.0, 1.0);
                        self.camera.fov_deg = 70.0 + t * 40.0;
                    }
                }
            }
            AppScreen::Multiplayer => {
                if contains(menu_back_rect(w, h), x, y) {
                    self.screen = AppScreen::MainMenu;
                }
            }
            AppScreen::Game => {}
        }
    }

    fn build_menu_hud(&self, w: f32, h: f32) -> (Vec<Rect>, Vec<RoundedRect>, Vec<Sprite>) {
        let mut rects = Vec::with_capacity(8);
        let mut rounded = Vec::with_capacity(20);
        let mut sprites = Vec::with_capacity(96);
        rects.push(Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
            rgba: [0.006, 0.008, 0.015, 1.0],
        });
        // Quiet indigo glass glow behind the brand; no tiled bands or scanlines.
        draw_rounded_rect(
            &mut rounded,
            Rect {
                x: w * 0.015,
                y: h * 0.17,
                w: (w * 0.52).min(760.0),
                h: h * 0.66,
                rgba: [1.0; 4],
            },
            h * 0.32,
            [0.035, 0.075, 0.18, 0.16],
            [0.018, 0.030, 0.080, 0.08],
        );

        // Rounded glass surface: edge, shadow, and dark translucent interior.
        let panel = menu_panel(w, h);
        draw_rounded_rect(
            &mut rounded,
            Rect {
                x: panel.x + 7.0,
                y: panel.y + 9.0,
                w: panel.w,
                h: panel.h,
                rgba: [1.0; 4],
            },
            24.0,
            [0.0, 0.0, 0.0, 0.24],
            [0.0, 0.0, 0.0, 0.24],
        );
        draw_rounded_rect(
            &mut rounded,
            panel,
            24.0,
            [0.30, 0.39, 0.60, 0.27],
            [0.18, 0.24, 0.40, 0.20],
        );
        draw_rounded_rect(
            &mut rounded,
            Rect {
                x: panel.x + 1.0,
                y: panel.y + 1.0,
                w: panel.w - 2.0,
                h: panel.h - 2.0,
                rgba: [1.0; 4],
            },
            23.0,
            [0.012, 0.016, 0.030, 0.94],
            [0.009, 0.012, 0.024, 0.96],
        );
        draw_rounded_rect(
            &mut rounded,
            Rect {
                x: panel.x + 22.0,
                y: panel.y + 1.5,
                w: (panel.w - 44.0).max(1.0),
                h: 1.5,
                rgba: [1.0; 4],
            },
            0.75,
            [0.78, 0.86, 1.0, 0.30],
            [0.78, 0.86, 1.0, 0.30],
        );

        let left_width = (panel.x - w * 0.16).max(80.0);
        let logo_size = (h * 0.12)
            .clamp(32.0, 86.0)
            .min(left_width / 7.0)
            .max(12.0);
        let logo_x = w * 0.09;
        let logo_y = h * 0.34;
        text_sprites(
            "CRAFTYA",
            logo_x,
            logo_y,
            logo_size,
            [0.94, 0.97, 1.0, 1.0],
            &mut sprites,
        );
        let kicker_size = (logo_size * 0.23).max(9.0).min(left_width / 14.0);
        text_sprites(
            "A BLOCK WORLD",
            logo_x + 2.0,
            logo_y - kicker_size * 1.8,
            kicker_size,
            [0.48, 0.68, 0.92, 0.92],
            &mut sprites,
        );
        let subtitle_size = (logo_size * 0.30)
            .clamp(10.0, 22.0)
            .min(left_width / 23.0);
        let subtitle = "EXPLORE  BUILD  SURVIVE";
        text_sprites(
            subtitle,
            logo_x + 3.0,
            logo_y + logo_size * 1.25,
            subtitle_size,
            [0.58, 0.65, 0.78, 0.94],
            &mut sprites,
        );
        text_sprites(
            "CRAFTYA  /  0.1",
            logo_x + 3.0,
            h * 0.88,
            (left_width / 16.0).clamp(8.0, 13.0),
            [0.42, 0.48, 0.61, 0.72],
            &mut sprites,
        );

        let title = match self.screen {
            AppScreen::MainMenu => "PLAY",
            AppScreen::Multiplayer => "MULTIPLAYER",
            AppScreen::Settings => "SETTINGS",
            AppScreen::Game => "",
        };
        let title_size = (panel.h * 0.055)
            .clamp(13.0, 26.0)
            .min((panel.w - 56.0).max(1.0) / title.chars().count().max(1) as f32);
        text_sprites(
            title,
            panel.x + 28.0,
            panel.y + panel.h * 0.12,
            title_size,
            [0.88, 0.91, 0.98, 1.0],
            &mut sprites,
        );

        match self.screen {
            AppScreen::MainMenu => {
                for (index, label) in ["Tek Oyuncu", "Cok Oyunculu", "Ayarlar"].iter().enumerate() {
                    let rect = menu_button_rect(w, h, index);
                    draw_menu_button(
                        &mut rounded,
                        &mut sprites,
                        rect,
                        label,
                        index == 0,
                        contains(rect, self.cursor_pos.0 as f32, self.cursor_pos.1 as f32),
                    );
                }
                text_sprites(
                    "LOCAL PLAY  /  BUILD YOUR WAY",
                    panel.x + 28.0,
                    panel.y + panel.h - 32.0,
                    11.0,
                    [0.48, 0.55, 0.68, 0.76],
                    &mut sprites,
                );
            }
            AppScreen::Multiplayer => {
                let message = "SERVER PLAY IS NOT AVAILABLE YET";
                let message_size = (panel.w - 56.0).max(1.0) / message.len() as f32;
                text_sprites(
                    message,
                    panel.x + 28.0,
                    panel.y + panel.h * 0.42,
                    message_size.min(13.0).max(8.0),
                    [0.63, 0.68, 0.77, 0.88],
                    &mut sprites,
                );
                let rect = menu_back_rect(w, h);
                draw_menu_button(
                    &mut rounded,
                    &mut sprites,
                    rect,
                    "Back",
                    false,
                    contains(rect, self.cursor_pos.0 as f32, self.cursor_pos.1 as f32),
                );
            }
            AppScreen::Settings => {
                let slider = menu_slider_rect(w, h);
                let value = ((self.camera.fov_deg - 70.0) / 40.0).clamp(0.0, 1.0);
                text_sprites(
                    "FIELD OF VIEW",
                    slider.x,
                    slider.y - 35.0,
                    14.0,
                    [0.68, 0.73, 0.84, 0.94],
                    &mut sprites,
                );
                let value_text = format!("{:.0}", self.camera.fov_deg);
                text_sprites(
                    &value_text,
                    slider.x + slider.w - text_width(&value_text, 14.0),
                    slider.y - 35.0,
                    14.0,
                    [0.79, 0.85, 0.97, 1.0],
                    &mut sprites,
                );
                draw_rounded_rect(
                    &mut rounded,
                    Rect {
                        x: slider.x,
                        y: slider.y,
                        w: slider.w,
                        h: slider.h,
                        rgba: [1.0; 4],
                    },
                    7.0,
                    [0.10, 0.13, 0.20, 1.0],
                    [0.10, 0.13, 0.20, 1.0],
                );
                draw_rounded_rect(
                    &mut rounded,
                    Rect {
                        x: slider.x,
                        y: slider.y,
                        w: slider.w * value,
                        h: slider.h,
                        rgba: [1.0; 4],
                    },
                    7.0,
                    [0.32, 0.49, 0.84, 0.96],
                    [0.24, 0.35, 0.64, 0.96],
                );
                draw_rounded_rect(
                    &mut rounded,
                    Rect {
                        x: slider.x + slider.w * value - 7.0,
                        y: slider.y - 5.0,
                        w: 14.0,
                        h: 24.0,
                        rgba: [1.0; 4],
                    },
                    7.0,
                    [0.80, 0.88, 1.0, 1.0],
                    [0.64, 0.72, 0.88, 1.0],
                );
                text_sprites(
                    "DRAG OR TAP TO ADJUST",
                    slider.x,
                    slider.y + 30.0,
                    11.0,
                    [0.43, 0.50, 0.63, 0.82],
                    &mut sprites,
                );
                let rect = menu_back_rect(w, h);
                draw_menu_button(
                    &mut rounded,
                    &mut sprites,
                    rect,
                    "Back",
                    false,
                    contains(rect, self.cursor_pos.0 as f32, self.cursor_pos.1 as f32),
                );
            }
            AppScreen::Game => {}
        }
        (rects, rounded, sprites)
    }

    /// Dokunmatik olay → mantıksal koordinat + bölge eşlemesi (M8b).
    ///
    /// Bölgeler (mantıksal px, sol-üst köken):
    /// - Sol alt (%40 w, %45 h altı): yüzen joystick (yürüme)
    /// - Sağ kenar (%82 w üstü): JUMP / BREAK / PLACE butonları
    /// - Kalan her yer: bakış sürükleme
    /// - Ölü ekranı: her dokunuş yeniden doğdurur.
    fn touch_event(&mut self, t: &Touch) {
        let scale = self.window.scale_factor();
        let size = self.window.inner_size();
        let w = size.width as f64 / scale;
        let h = size.height as f64 / scale;
        let x = t.location.x / scale;
        let y = t.location.y / scale;
        self.touch.seen = true;
        if self.screen != AppScreen::Game {
            match t.phase {
                TouchPhase::Started => self.menu_press = Some((t.id, x, y)),
                TouchPhase::Moved => {
                    if self.menu_press.map(|(id, _, _)| id) == Some(t.id)
                        && self.screen == AppScreen::Settings
                    {
                        self.menu_action_at(x as f32, y as f32, w as f32, h as f32);
                    }
                }
                TouchPhase::Ended => {
                    if self.menu_press.map(|(id, _, _)| id) == Some(t.id) {
                        self.menu_action_at(x as f32, y as f32, w as f32, h as f32);
                    }
                    self.menu_press = None;
                }
                TouchPhase::Cancelled => self.menu_press = None,
            }
            return;
        }
        match t.phase {
            TouchPhase::Started => {
                if self.dead {
                    self.respawn();
                    return;
                }
                if x > w * 0.80 {
                    if y > h * 0.58 && y <= h * 0.78 {
                        self.touch.jump_id = Some(t.id);
                        return;
                    }
                    if y > h * 0.38 && y <= h * 0.58 {
                        // Basılı tutma kırması — ilerleme update()'de işlenir.
                        self.touch.break_id = Some(t.id);
                        return;
                    }
                    if y > h * 0.18 && y <= h * 0.38 {
                        self.touch.place_id = Some(t.id);
                        self.place_block();
                        return;
                    }
                }
                if x < w * 0.25 && y > h * 0.45 {
                    self.touch.dpad = Some((t.id, x, y, x, y));
                } else {
                    self.touch.look = Some((t.id, x, y));
                }
            }
            TouchPhase::Moved => {
                if let Some((id, ox, oy, _, _)) = self.touch.dpad {
                    if id == t.id {
                        self.touch.dpad = Some((id, ox, oy, x, y));
                    }
                }
                if let Some((id, lx, ly)) = self.touch.look {
                    if id == t.id {
                        // Aynı hassasiyet — kamera.rotate px cinsinden
                        self.camera.rotate((x - lx) as f32, (y - ly) as f32);
                        self.touch.look = Some((id, x, y));
                    }
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if self.touch.look.map(|(id, _, _)| id) == Some(t.id) {
                    self.touch.look = None;
                }
                if self.touch.dpad.map(|(id, _, _, _, _)| id) == Some(t.id) {
                    self.touch.dpad = None;
                }
                if self.touch.jump_id == Some(t.id) {
                    self.touch.jump_id = None;
                }
                if self.touch.break_id == Some(t.id) {
                    self.touch.break_id = None;
                }
                if self.touch.place_id == Some(t.id) {
                    self.touch.place_id = None;
                }
            }
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth_view = create_depth(&self.device, width, height);
    }

    fn key(&mut self, code: KeyCode, state: ElementState) {
        if self.screen != AppScreen::Game {
            if state == ElementState::Pressed {
                match code {
                    KeyCode::Escape => self.screen = AppScreen::MainMenu,
                    KeyCode::Enter | KeyCode::NumpadEnter => {
                        if self.screen == AppScreen::MainMenu {
                            self.screen = AppScreen::Game;
                            self.last = Instant::now();
                        } else {
                            self.screen = AppScreen::MainMenu;
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        match state {
            ElementState::Pressed => {
                // Ölü ekranı: Space/Enter ile yeniden doğ
                if self.dead
                    && matches!(code, KeyCode::Space | KeyCode::Enter | KeyCode::NumpadEnter)
                {
                    self.respawn();
                    return;
                }
                // 1-9: hotbar seçimi
                if let KeyCode::Digit1
                | KeyCode::Digit2
                | KeyCode::Digit3
                | KeyCode::Digit4
                | KeyCode::Digit5
                | KeyCode::Digit6
                | KeyCode::Digit7
                | KeyCode::Digit8
                | KeyCode::Digit9 = code
                {
                    let n = match code {
                        KeyCode::Digit1 => 1,
                        KeyCode::Digit2 => 2,
                        KeyCode::Digit3 => 3,
                        KeyCode::Digit4 => 4,
                        KeyCode::Digit5 => 5,
                        KeyCode::Digit6 => 6,
                        KeyCode::Digit7 => 7,
                        KeyCode::Digit8 => 8,
                        _ => 9,
                    };
                    self.inventory.select(n - 1);
                    return;
                }
                self.keys.insert(code);
            }
            ElementState::Released => {
                self.keys.remove(&code);
            }
        }
    }

    fn mouse(&mut self, dx: f32, dy: f32) {
        if self.grabbed {
            self.camera.rotate(dx, dy);
        }
    }

    fn scroll(&mut self, dy: f32) {
        if dy.abs() > 0.0 {
            self.inventory.cycle_selected(if dy > 0.0 { 1 } else { -1 });
        }
    }

    /// Sol tık: hedef bloğu kır.
    fn break_block(&mut self) {
        let eye = (self.camera.pos.x as f64, self.camera.pos.y as f64, self.camera.pos.z as f64);
        let f = self.camera.forward();
        let Some(hit) = raycast(&self.world, eye, (f.x as f64, f.y as f64, f.z as f64), 6.0)
        else {
            return;
        };
        if hit.y < MIN_Y || hit.y >= MAX_Y {
            return;
        }
        let (cx, cz) = (hit.x.div_euclid(16), hit.z.div_euclid(16));
        let Some(chunk) = self.world.get_mut(&ChunkPos::new(cx, cz)) else {
            return;
        };
        let lx = hit.x.rem_euclid(16) as usize;
        let lz = hit.z.rem_euclid(16) as usize;
        chunk.set_block(lx, hit.y, lz, 0);
        self.rebuild_chunk(ChunkPos::new(cx, cz));
    }

    /// Sağ tık: seçili bloğu yüzeye yerleştir.
    fn place_block(&mut self) {
        let eye = (self.camera.pos.x as f64, self.camera.pos.y as f64, self.camera.pos.z as f64);
        let f = self.camera.forward();
        let Some(hit) = raycast(&self.world, eye, (f.x as f64, f.y as f64, f.z as f64), 6.0)
        else {
            return;
        };
        let (tx, ty, tz) = (
            hit.x + hit.normal.0,
            hit.y + hit.normal.1,
            hit.z + hit.normal.2,
        );
        if ty < MIN_Y || ty >= MAX_Y {
            return;
        }
        let Some(stack) = self.inventory.selected_stack() else {
            return;
        };
        if !HOTBAR_ITEMS.contains(&stack.item) {
            return;
        }
        let (cx, cz) = (tx.div_euclid(16), tz.div_euclid(16));
        let Some(chunk) = self.world.get_mut(&ChunkPos::new(cx, cz)) else {
            return;
        };
        let lx = tx.rem_euclid(16) as usize;
        let lz = tz.rem_euclid(16) as usize;
        let cur = chunk.block(lx, ty, lz);
        if cur != 0 && cur != 9999 {
            return; // dolu hücreye yerleştirilemez
        }
        chunk.set_block(lx, ty, lz, stack.item);
        self.inventory.consume_selected(1);
        self.rebuild_chunk(ChunkPos::new(cx, cz));
    }

    /// Bir chunk'ın mesh'ini yeniden üret ve GPU tamponunu tazele (M11:
    /// tüm dünya değil — sadece değişen chunk).
    fn rebuild_chunk(&mut self, pos: ChunkPos) {
        let Some(chunk) = self.world.get(&pos) else {
            return;
        };
        let meshes = build_chunk_meshes(chunk, &self.atlas);
        self.chunk_gpu.insert(pos, ChunkGpu::upload(&self.device, &meshes));
    }

    /// Chunk akışı: merkezi oyuncuya taşı, dışarıda kalanları boşalt,
    /// bütçe kadar yeni chunk üret (M11).
    fn stream_chunks(&mut self) {
        let cam = self.camera.pos;
        let evicted = self.manager.set_center(cam.x, cam.z);
        for pos in &evicted {
            self.world.remove(pos);
            self.chunk_gpu.remove(pos);
        }
        for pos in self.manager.pending() {
            let chunk = self.gen.generate(pos);
            let meshes = build_chunk_meshes(&chunk, &self.atlas);
            self.chunk_gpu.insert(pos, ChunkGpu::upload(&self.device, &meshes));
            self.world.insert(pos, chunk);
            self.manager.mark_loaded(pos);
        }
    }

    fn update(&mut self) {
        if self.screen != AppScreen::Game {
            return;
        }
        let dt = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();

        // M11: frame başına chunk akışı (bütçe: STREAM_BUDGET)
        self.stream_chunks();

        // Gün döngüsü: gündüz/gece + saat (HUD + shader ambient'i)
        self.time_of_day = (self.time_of_day + dt) % DAY_LEN;
        let sun = (self.time_of_day / DAY_LEN * std::f32::consts::TAU).sin();
        let t = ((sun + 0.15) / 0.45).clamp(0.0, 1.0);
        self.day_factor = (t * t * (3.0 - 2.0 * t)).clamp(0.06, 1.0);

        if self.dead {
            self.aim = None;
            self.break_progress = 0.0;
            self.break_target = None;
        } else {
            // Nişanlanan blok (seçim çerçevesi + kırma hedefi)
            let eye = (
                self.camera.pos.x as f64,
                self.camera.pos.y as f64,
                self.camera.pos.z as f64,
            );
            let f = self.camera.forward();
            self.aim = raycast(&self.world, eye, (f.x as f64, f.y as f64, f.z as f64), 6.0)
                .map(|h| (h.x, h.y, h.z));
            self.physics(dt);
            self.update_breaking(dt);
        }

        // FPS + durum çubuğu (0.5 sn'de bir)
        self.fps_frames += 1;
        let elapsed = self.fps_last.elapsed().as_secs_f32();
        if elapsed >= 0.5 {
            let fps = (self.fps_frames as f32 / elapsed) as u32;
            self.window.set_title(&format!(
                "Craftya | {} FPS | chunk {}/{} | slot {} | WASD yurur, Space zipla, sol tik basili tut kir",
                fps,
                self.manager.loaded_count(),
                self.manager.desired_count(),
                self.inventory.selected + 1
            ));
            self.fps_value = fps;
            self.fps_frames = 0;
            self.fps_last = Instant::now();
        }
    }

    /// Oyuncu fiziği (M12): yürüme, yerçekimi, çarpışma, zıplama, düşme hasarı.
    fn physics(&mut self, dt: f32) {
        // — Yatay girdi (loksenel: z=ileri, x=sağ) → dünya yönü —
        let mut wish = Vec3::ZERO;
        if self.keys.contains(&KeyCode::KeyW) {
            wish.z += 1.0;
        }
        if self.keys.contains(&KeyCode::KeyS) {
            wish.z -= 1.0;
        }
        if self.keys.contains(&KeyCode::KeyD) {
            wish.x += 1.0;
        }
        if self.keys.contains(&KeyCode::KeyA) {
            wish.x -= 1.0;
        }
        if let Some((_, ox, oy, lx, ly)) = self.touch.dpad {
            const DEAD: f64 = 18.0;
            let dx = lx - ox;
            let dy = ly - oy;
            if dx < -DEAD {
                wish.x -= 1.0;
            } else if dx > DEAD {
                wish.x += 1.0;
            }
            if dy < -DEAD {
                wish.z += 1.0;
            } else if dy > DEAD {
                wish.z -= 1.0;
            }
        }
        let (sy, cy) = (self.camera.yaw.sin(), self.camera.yaw.cos());
        // forward=(sy,0,cy), right=(-cy,0,sy)
        let dir = Vec3::new(sy * wish.z - cy * wish.x, 0.0, cy * wish.z + sy * wish.x);
        let (mut dx, mut dz) = (0.0f32, 0.0f32);
        if dir.length_squared() > 0.0 {
            let step = dir.normalize() * (WALK_SPEED * dt);
            dx = step.x;
            dz = step.z;
        }

        // — Su kontrolü (ayak hizası) —
        let feet0 = self.camera.pos.y - EYE_H;
        let bx = self.camera.pos.x as i32;
        let bz = self.camera.pos.z as i32;
        let in_water = block_at(&self.world, bx, (feet0 + 0.1) as i32, bz) == 9999
            || block_at(&self.world, bx, (feet0 + 1.0) as i32, bz) == 9999;

        // — Zıplama / yüzme —
        let jump = self.keys.contains(&KeyCode::Space) || self.touch.jump_id.is_some();
        if jump {
            if self.on_ground {
                self.vel_y = JUMP_V;
                self.on_ground = false;
                self.peak_feet = feet0;
            } else if in_water {
                // Yüzme: basılı tutarken yukarı itici
                self.vel_y = (self.vel_y + 24.0 * dt).max(4.5);
            }
        }
        // Yerçekimi + su direnci
        self.vel_y -= GRAVITY * dt;
        if in_water {
            self.vel_y *= 0.82;
        }
        if self.vel_y < -48.0 {
            self.vel_y = -48.0;
        }
        let dy = self.vel_y * dt;

        // — Hareket + blok çarpışması (eksen ayrık, ara adımlı) —
        self.move_with_collision(dx, dy, dz);

        // — Zemin / düşme zirvesi takibi —
        let feet = self.camera.pos.y - EYE_H;
        if self.on_ground {
            self.peak_feet = feet;
        } else if feet > self.peak_feet {
            self.peak_feet = feet;
        }
    }

    /// Eksen ayrık, ara adımlı hareket. Çarpışmada konumu geri alır;
    /// aşağı inişte `on_ground` + düşme hasarı üretir.
    fn move_with_collision(&mut self, dx: f32, dy: f32, dz: f32) {
        // Oyuncunun chunk'ı henüz yüklenmediyse don — içine düşmeyi önle.
        let ccx = (self.camera.pos.x.floor() as i32).div_euclid(16);
        let ccz = (self.camera.pos.z.floor() as i32).div_euclid(16);
        if !self.manager.is_loaded(ChunkPos::new(ccx, ccz)) {
            return;
        }
        let mut rem = Vec3::new(dx, dy, dz);
        let mut landed = false;
        while rem.length_squared() > 1e-12 {
            let step = rem.clamp_length_max(0.04);
            rem -= step;
            if step.x != 0.0 {
                let old = self.camera.pos.x;
                self.camera.pos.x += step.x;
                let (min, max) = self.player_aabb();
                if hits_solid(&self.world, min, max) {
                    self.camera.pos.x = old;
                }
            }
            if step.z != 0.0 {
                let old = self.camera.pos.z;
                self.camera.pos.z += step.z;
                let (min, max) = self.player_aabb();
                if hits_solid(&self.world, min, max) {
                    self.camera.pos.z = old;
                }
            }
            if step.y != 0.0 {
                let old = self.camera.pos.y;
                self.camera.pos.y += step.y;
                let (min, max) = self.player_aabb();
                if hits_solid(&self.world, min, max) {
                    self.camera.pos.y = old;
                    if step.y < 0.0 {
                        landed = true;
                    }
                    self.vel_y = 0.0;
                }
            }
        }
        if landed {
            if !self.on_ground {
                self.land(); // ilk iniş: düşme hasarı
            }
            self.on_ground = true;
        } else if dy <= 0.0 {
            // Yukarı hareket değilse ve engel yoksa havadayız
            self.on_ground = false;
        }
    }

    /// İlk iniş: 3 blok üzeri düşüşten hasar; ölüm → ölü ekranı.
    fn land(&mut self) {
        let feet = self.camera.pos.y - EYE_H;
        let fall = self.peak_feet - feet;
        if fall > 3.0 {
            let dmg = (fall - 3.0) as u32;
            if dmg > 0 {
                self.health = self.health.saturating_sub(dmg.min(255) as u8);
                platform_log(&format!("düşme hasarı -{dmg} (can={})", self.health));
                if self.health == 0 {
                    self.die();
                }
            }
        }
        self.peak_feet = feet;
    }

    /// Ölü ekranı.
    fn die(&mut self) {
        self.dead = true;
        self.vel_y = 0.0;
        platform_log("oyuncu öldü — yeniden doğmak için dokun / Space");
    }

    /// Spawn noktasında yeniden doğ.
    fn respawn(&mut self) {
        self.camera.pos = self.spawn;
        self.vel_y = 0.0;
        self.health = 20;
        self.dead = false;
        self.on_ground = false;
        self.peak_feet = self.spawn.y - EYE_H;
        self.break_progress = 0.0;
        self.break_target = None;
        platform_log("yeniden doğuldu");
    }

    /// Oyuncu AABB'si (kamera konumundan türetilir).
    fn player_aabb(&self) -> (Vec3, Vec3) {
        let p = self.camera.pos;
        let feet = p.y - EYE_H;
        (
            Vec3::new(p.x - PLAYER_HALF, feet, p.z - PLAYER_HALF),
            Vec3::new(p.x + PLAYER_HALF, feet + PLAYER_HEIGHT, p.z + PLAYER_HALF),
        )
    }

    /// Basılı tutma kırması: hedef sabitken ilerleme birikir, dolunca kır.
    fn update_breaking(&mut self, dt: f32) {
        let breaking = self.mouse_break || self.touch.break_id.is_some();
        if !breaking {
            self.break_progress = 0.0;
            self.break_target = None;
            return;
        }
        let Some(key) = self.aim else {
            self.break_progress = 0.0;
            self.break_target = None;
            return;
        };
        if self.break_target != Some(key) {
            self.break_target = Some(key);
            self.break_progress = 0.0;
        }
        let state = block_at(&self.world, key.0, key.1, key.2);
        let total = break_seconds(state);
        if !total.is_finite() {
            return; // bedrock
        }
        self.break_progress += dt / total;
        if self.break_progress >= 1.0 {
            self.break_block();
            self.break_progress = 0.0;
            self.break_target = None;
        }
    }

    /// Gömülü HUD öğelerini kur (M8c): splash, durum metni, hotbar,
    /// dokunmatik joystick + butonlar. Mantıksal piksel, sol-üst köken.
    fn build_hud(&self) -> (Vec<Rect>, Vec<RoundedRect>, Vec<Sprite>) {
        let scale = self.window.scale_factor() as f32;
        let size = self.window.inner_size();
        let w = size.width as f32 / scale;
        let h = size.height as f32 / scale;
        let touch_ui = self.touch.seen || cfg!(target_os = "android");
        let mut rects: Vec<Rect> = Vec::new();
        let mut sprites: Vec<Sprite> = Vec::new();
        if self.screen != AppScreen::Game {
            return self.build_menu_hud(w, h);
        }

        // ── Özel açılış ekranı (splash): ~3 sn fade ──
        let t = self.started.elapsed().as_secs_f32();
        if t < 3.0 {
            let a = if t < 0.25 {
                t / 0.25
            } else if t > 2.0 {
                (3.0 - t).clamp(0.0, 1.0)
            } else {
                1.0
            };
            rects.push(Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
                rgba: [0.03, 0.04, 0.08, a],
            });
            let logo = (w * 0.10).clamp(36.0, 110.0);
            let tw = text_width("CRAFTYA", logo);
            text_sprites(
                "CRAFTYA",
                (w - tw) / 2.0,
                h * 0.30,
                logo,
                [1.0, 1.0, 1.0, a],
                &mut sprites,
            );
            let sub = "clean-room minecraft java portu";
            let ss = (logo * 0.28).max(12.0);
            text_sprites(
                sub,
                (w - text_width(sub, ss)) / 2.0,
                h * 0.30 + logo * 1.2,
                ss,
                [0.72, 0.78, 0.9, a],
                &mut sprites,
            );
            let hint = if touch_ui { "dokun ve basla" } else { "tikla ve basla" };
            let hs = (logo * 0.24).max(11.0);
            let blink = 0.55 + 0.45 * (t * 3.0).sin();
            text_sprites(
                hint,
                (w - text_width(hint, hs)) / 2.0,
                h * 0.78,
                hs,
                [0.65, 0.7, 0.8, a * blink],
                &mut sprites,
            );
        }

        // ── Durum satırı (üst sol): FPS + chunk + oyun saati ──
        let fs = (h * 0.032).clamp(11.0, 22.0);
        let mins = ((self.time_of_day / DAY_LEN) * 1440.0 + 360.0) % 1440.0;
        let status = format!(
            "{} FPS  chunk {}/{}  {:02}:{:02}",
            self.fps_value,
            self.manager.loaded_count(),
            self.manager.desired_count(),
            (mins / 60.0) as u32,
            (mins % 60.0) as u32
        );
        text_sprites(&status, 8.0, 6.0, fs, [1.0, 1.0, 1.0, 0.9], &mut sprites);

        // ── Nişangâh (ortada) ──
        let cx = w * 0.5;
        let cy = h * 0.5;
        let ch = (h * 0.022).clamp(7.0, 16.0);
        rects.push(Rect {
            x: cx - ch,
            y: cy - 1.0,
            w: ch * 2.0,
            h: 2.0,
            rgba: [1.0, 1.0, 1.0, 0.85],
        });
        rects.push(Rect {
            x: cx - 1.0,
            y: cy - ch,
            w: 2.0,
            h: ch * 2.0,
            rgba: [1.0, 1.0, 1.0, 0.85],
        });

        // ── Hotbar (alt orta — mobilde büyütülür) ──
        // Minecraft HUD PNG'leri 2x kaynak çözünürlükte; mantıksal GUI
        // ölçeğini koruyup sprite'ı yarım kaynak pikselde çiz.
        let hb_scale = if touch_ui { 2.0 } else { 1.6 };
        let sprite_scale = hb_scale * 0.5;
        let hb_w = self.hud.hotbar_w as f32 * sprite_scale;
        let hb_h = self.hud.hotbar_h as f32 * sprite_scale;
        let margin = if touch_ui { 12.0 } else { 8.0 };
        let hb_x = ((w - hb_w) / 2.0).max(0.0);
        let hb_y = h - hb_h - margin;
        sprites.push(Sprite {
            tex: Tex::Hotbar,
            x: hb_x,
            y: hb_y,
            w: hb_w,
            h: hb_h,
            rgba: [1.0; 4],
            glyph: None,
            uv: None,
        });
        // ── Eşya ikonları (atlas bölgesi, vanilla slot konumu3+20i) ──
        let isz = 16.0 * hb_scale;
        for i in 0..9usize {
            let Some(stack) = self.inventory.slots.get(i).copied().flatten() else {
                continue;
            };
            let uv = uv_rect(stack.item, FaceClass::Top, &self.atlas);
            sprites.push(Sprite {
                tex: Tex::Atlas,
                x: hb_x + (3.0 + 20.0 * i as f32) * hb_scale,
                y: hb_y + 3.0 * hb_scale,
                w: isz,
                h: isz,
                rgba: [1.0; 4],
                glyph: None,
                uv: Some(uv),
            });
        }
        // Seçim çerçevesi (vanilla hotbar: slot 20px, seçim 24px, -1px)
        let sel = self.inventory.selected as f32;
        sprites.push(Sprite {
            tex: Tex::Selection,
            x: hb_x + (sel * 20.0 - 1.0) * hb_scale,
            y: hb_y - hb_scale,
            w: self.hud.sel_w as f32 * sprite_scale,
            h: self.hud.sel_h as f32 * sprite_scale,
            rgba: [1.0; 4],
            glyph: None,
            uv: None,
        });

        // Vanilla HUD sprite'ları (18x18 @2x kaynak): kalp/kap ve açlık.
        let icon = 18.0 * sprite_scale;
        let icon_step = 10.0 * hb_scale;
        let hy = hb_y - icon - 2.0 * hb_scale;
        // Kapları önce çiz, ardından dolu/yarım kalpleri üstüne koy.
        for i in 0..10u32 {
            let x = hb_x + i as f32 * icon_step;
            sprites.push(Sprite {
                tex: Tex::HeartContainer,
                x,
                y: hy,
                w: icon,
                h: icon,
                rgba: [1.0; 4],
                glyph: None,
                uv: None,
            });
        }
        for i in 0..10u32 {
            let x = hb_x + i as f32 * icon_step;
            let hp = self.health as i32 - (i as i32) * 2;
            let tex = if hp >= 2 {
                Some(Tex::HeartFull)
            } else if hp == 1 {
                Some(Tex::HeartHalf)
            } else {
                None
            };
            if let Some(tex) = tex {
                sprites.push(Sprite {
                    tex,
                    x,
                    y: hy,
                    w: icon,
                    h: icon,
                    rgba: [1.0; 4],
                    glyph: None,
                    uv: None,
                });
            }
        }
        // Hunger is currently always full (survival hunger simulation is not
        // implemented yet), but use the original food HUD sprite and layout.
        let food_x = hb_x + hb_w - 10.0 * icon_step;
        for i in 0..10u32 {
            sprites.push(Sprite {
                tex: Tex::FoodFull,
                x: food_x + i as f32 * icon_step,
                y: hy,
                w: icon,
                h: icon,
                rgba: [1.0; 4],
                glyph: None,
                uv: None,
            });
        }

        // ── Kırma ilerleme çubuğu (nişangâhın altında) ──
        if self.break_progress > 0.0 {
            let bw = (w * 0.14).clamp(70.0, 220.0);
            let bh = (h * 0.016).clamp(6.0, 14.0);
            let bx = (w - bw) / 2.0;
            let by = cy + ch + 10.0;
            rects.push(Rect {
                x: bx,
                y: by,
                w: bw,
                h: bh,
                rgba: [0.05, 0.05, 0.08, 0.7],
            });
            rects.push(Rect {
                x: bx,
                y: by,
                w: bw * self.break_progress.clamp(0.0, 1.0),
                h: bh,
                rgba: [0.25, 0.9, 0.35, 1.0],
            });
        }
        // Slot numaraları (seçili olan parlak)
        let ns = (hb_h * 0.32).max(9.0);
        for i in 0..9u32 {
            let sx = hb_x + (11.0 + 20.0 * i as f32) * hb_scale;
            let alpha = if i as usize == self.inventory.selected {
                1.0
            } else {
                0.5
            };
            text_sprites(
                &(i + 1).to_string(),
                sx - ns * 0.3,
                hb_y - ns - 3.0,
                ns,
                [1.0, 1.0, 1.0, alpha],
                &mut sprites,
            );
        }

        // ── Dokunmatik kontroller (yalnız dokunmatik cihaz / ilk dokunuştan sonra) ──
        if touch_ui {
            // Yüzen joystick kılavuzu (sol alt)
            let d = (w * 0.20).min(h * 0.28);
            let dx0 = w * 0.03;
            let dy0 = h * 0.50;
            rects.push(Rect {
                x: dx0,
                y: dy0,
                w: d,
                h: d,
                rgba: [1.0, 1.0, 1.0, 0.08],
            });
            let ls = d * 0.24;
            text_sprites("W", dx0 + d * 0.5 - ls * 0.3, dy0 + d * 0.10, ls, [1.0, 1.0, 1.0, 0.5], &mut sprites);
            text_sprites("A", dx0 + d * 0.14, dy0 + d * 0.5 - ls * 0.5, ls, [1.0, 1.0, 1.0, 0.5], &mut sprites);
            text_sprites("S", dx0 + d * 0.5 - ls * 0.3, dy0 + d * 0.68, ls, [1.0, 1.0, 1.0, 0.5], &mut sprites);
            text_sprites("D", dx0 + d * 0.72, dy0 + d * 0.5 - ls * 0.5, ls, [1.0, 1.0, 1.0, 0.5], &mut sprites);
            // Aktif çubuk: parmağın başlangıç konumunda
            if let Some((_, _, _, lx, ly)) = self.touch.dpad {
                let bw = d * 0.34;
                rects.push(Rect {
                    x: lx as f32 - bw / 2.0,
                    y: ly as f32 - bw / 2.0,
                    w: bw,
                    h: bw,
                    rgba: [1.0, 1.0, 1.0, 0.28],
                });
            }
            // Sağ kenar butonları: JUMP / BREAK / PLACE
            let bw = w * 0.16;
            let bx = w - bw - w * 0.02;
            let bh = h * 0.18;
            for (label, y0, active) in [
                ("JUMP", 0.58f32, self.touch.jump_id.is_some()),
                ("BREAK", 0.38, self.touch.break_id.is_some()),
                ("PLACE", 0.18, self.touch.place_id.is_some()),
            ] {
                let a = if active { 0.38 } else { 0.14 };
                rects.push(Rect {
                    x: bx,
                    y: h * y0,
                    w: bw,
                    h: bh,
                    rgba: [1.0, 1.0, 1.0, a],
                });
                let ts = (bh * 0.30).max(10.0);
                text_sprites(
                    label,
                    bx + (bw - text_width(label, ts)) / 2.0,
                    h * y0 + bh * 0.5 - ts * 0.5,
                    ts,
                    [1.0, 1.0, 1.0, 0.92],
                    &mut sprites,
                );
            }
        }

        // ── Ölü ekranı (en üstte) ──
        if self.dead {
            rects.push(Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
                rgba: [0.14, 0.01, 0.02, 0.74],
            });
            let ts = (w * 0.07).clamp(22.0, 72.0);
            let title = "OYUN BITTI";
            text_sprites(
                title,
                (w - text_width(title, ts)) / 2.0,
                h * 0.30,
                ts,
                [1.0, 1.0, 1.0, 1.0],
                &mut sprites,
            );
            let hs = (ts * 0.40).max(13.0);
            let hint = if touch_ui {
                "yeniden dogmak icin dokun"
            } else {
                "yeniden dogmak icin Space"
            };
            text_sprites(
                hint,
                (w - text_width(hint, hs)) / 2.0,
                h * 0.30 + ts * 1.35,
                hs,
                [1.0, 0.82, 0.82, 0.95],
                &mut sprites,
            );
        }

        (rects, Vec::new(), sprites)
    }

    fn render(&mut self) -> Result<(), String> {
        // Pencere boyutu surface ile eşleşmiyorsa yeniden yapılandır
        // (Android'de başlangıç boyutu 0 olabilir — siyah ekran kurtarması)
        let isz = self.window.inner_size();
        if isz.width > 0
            && isz.height > 0
            && (isz.width != self.config.width || isz.height != self.config.height)
        {
            self.resize(isz.width, isz.height);
        }
        let frame = self
            .surface
            .get_current_texture()
            .map_err(|e| format!("swapchain: {e}"))?;
        let view = frame.texture.create_view(&Default::default());

        if self.screen != AppScreen::Game {
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("menu-encoder"),
                });
            {
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("menu-clear"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.006,
                                g: 0.008,
                                b: 0.015,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
            }
            let sf = self.window.scale_factor();
            let (lw, lh) = (
                isz.width as f32 / sf as f32,
                isz.height as f32 / sf as f32,
            );
            let (rects, rounded, sprites) = self.build_hud();
            self.hud.render(
                &mut encoder,
                &view,
                &self.queue,
                lw,
                lh,
                &rects,
                &rounded,
                &sprites,
            );
            self.queue.submit(Some(encoder.finish()));
            frame.present();
            if !self.logged_first_frame {
                self.logged_first_frame = true;
                platform_log("ilk kare çizildi ✓ (main menu)");
            }
            return Ok(());
        }

        let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
        let vp = self.camera.view_proj(aspect);
        let time = self.started.elapsed().as_secs_f32();
        write_uniform(
            &self.queue,
            &self.uniform_opaque,
            vp,
            0.0,
            0.0,
            self.day_factor,
        );
        write_uniform(
            &self.queue,
            &self.uniform_water,
            vp,
            time,
            self.water_frames(),
            self.day_factor,
        );

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("encoder"),
            });
        // 1) opak geçiş
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("opaque-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // Gökyüzü: gündüz (0.53,0.81,0.92) ↔ gece (0.02,0.03,0.06)
                        load: wgpu::LoadOp::Clear({
                            let d = self.day_factor as f64;
                            wgpu::Color {
                                r: 0.02 + (0.53 - 0.02) * d,
                                g: 0.03 + (0.81 - 0.03) * d,
                                b: 0.06 + (0.92 - 0.06) * d,
                                a: 1.0,
                            }
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline_opaque);
            pass.set_bind_group(0, &self.uniform_opaque_bg, &[]);
            pass.set_bind_group(1, &self.atlas_bg, &[]);
            // Önce frustum culling; görünmeyen chunk'lar için draw call yok.
            for (pos, g) in &self.chunk_gpu {
                if g.n_opaque == 0
                    || !chunk_in_frustum(vp, *pos, g.bounds_min_y, g.bounds_max_y)
                {
                    continue;
                }
                pass.set_vertex_buffer(0, g.vb_opaque.slice(..));
                pass.set_index_buffer(g.ib_opaque.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..g.n_opaque, 0, 0..1);
            }
        }
        // 2) su geçış (derinlik yazmasız; uzak (Far) chunk'larda LOD ile atlanır)
        let any_water = self.chunk_gpu.values().any(|g| g.n_water > 0);
        if any_water {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline_water);
            pass.set_bind_group(0, &self.uniform_water_bg, &[]);
            pass.set_bind_group(1, &self.water_bg, &[]);
            let cam = self.camera.pos;
            for (pos, g) in &self.chunk_gpu {
                if g.n_water == 0
                    || !chunk_in_frustum(vp, *pos, g.bounds_min_y, g.bounds_max_y)
                {
                    continue;
                }
                // LOD: uzak chunk'ların su geçişi atlanır (M11)
                let dx = (pos.0 as f32 + 0.5) * 16.0 - cam.x;
                let dz = (pos.1 as f32 + 0.5) * 16.0 - cam.z;
                let dist_chunks = (dx * dx + dz * dz).sqrt() / 16.0;
                if lod_level_for_distance(dist_chunks) == LodLevel::Far {
                    continue;
                }
                pass.set_vertex_buffer(0, g.vb_water.slice(..));
                pass.set_index_buffer(g.ib_water.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..g.n_water, 0, 0..1);
            }
        }
        // 3) Blok seçim çerçevesi (bakılan bloğun12 kenarı, çizgi listesi)
        if let Some((bx, by, bz)) = self.aim {
            let e = 0.005f32;
            let (x0, y0, z0) = (bx as f32 - e, by as f32 - e, bz as f32 - e);
            let (x1, y1, z1) = (
                bx as f32 + 1.0 + e,
                by as f32 + 1.0 + e,
                bz as f32 + 1.0 + e,
            );
            // 8 köşe: alt yüz0-3 (saat yönü), üst yüz4-7
            let corners: [[f32; 3]; 8] = [
                [x0, y0, z0],
                [x1, y0, z0],
                [x1, y0, z1],
                [x0, y0, z1],
                [x0, y1, z0],
                [x1, y1, z0],
                [x1, y1, z1],
                [x0, y1, z1],
            ];
            let edges: [usize; 24] = [
                0, 1, 1, 2, 2, 3, 3, 0, // alt
                4, 5, 5, 6, 6, 7, 7, 4, // üst
                0, 4, 1, 5, 2, 6, 3, 7, // dikey
            ];
            let mut verts = [0f32; 24 * 3];
            for (i, &ci) in edges.iter().enumerate() {
                verts[i * 3..i * 3 + 3].copy_from_slice(&corners[ci]);
            }
            self.queue
                .write_buffer(&self.outline_buf, 0, bytemuck::cast_slice(&verts));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("outline-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.outline_pipeline);
            pass.set_bind_group(0, &self.uniform_opaque_bg, &[]);
            pass.set_vertex_buffer(0, self.outline_buf.slice(..));
            pass.draw(0..24, 0..1);
        }
        // 4) Gömülü HUD geçişi (splash + metin + hotbar + dokunmatik)
        {
            let sf = self.window.scale_factor();
            let isz = self.window.inner_size();
            let (lw, lh) = (
                isz.width as f32 / sf as f32,
                isz.height as f32 / sf as f32,
            );
            let (hud_rects, hud_rounded, hud_sprites) = self.build_hud();
            self.hud.render(
                &mut encoder,
                &view,
                &self.queue,
                lw,
                lh,
                &hud_rects,
                &hud_rounded,
                &hud_sprites,
            );
        }
        self.queue.submit(Some(encoder.finish()));
        frame.present();
        if !self.logged_first_frame {
            self.logged_first_frame = true;
            platform_log("ilk kare çizildi ✓");
        }
        Ok(())
    }

    /// Su şeridindeki kare sayısı (yoksa 0).
    fn water_frames(&self) -> f32 {
        // Şerit State'e alınmadıysa 0 — ama world'de su varsa strip zorunlu.
        self.water_frame_count as f32
    }
}

/// Pencereyi açar ve oyun döngüsünü çalıştırır (async — GPU kurulumu içerir).
pub async fn run_app() -> Result<(), Box<dyn std::error::Error>> {
    // Android'de giriş `android_main` (extract_step ile); masaüstü burada.
    #[cfg(target_os = "android")]
    {
        return Err("android'da giriş android_main üzerinden".into());
    }
    #[cfg(not(target_os = "android"))]
    {
        let event_loop = EventLoop::new()?;
        return run_with_event_loop(event_loop).await;
    }
}

/// Ortak olay döngüsü gövdesi — masaüstü `run_app` ve Android `android_main` paylaşır.
async fn run_with_event_loop(
    event_loop: EventLoop<()>,
    #[cfg(target_os = "android")] extract_step: Option<Box<dyn FnMut(usize) -> bool>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let window = Arc::new(
        WindowBuilder::new()
            .with_title("Craftya")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
            .build(&event_loop)?,
    );

    // ── Android: hazırlık tamamen olay döngüsü içinde, parça parça ──
    // (uzun tek blok ANR "yanıt vermiyor" tetiklerdi; girdi her turda işlenir)
    #[cfg(target_os = "android")]
    {
        platform_log("olay döngüsü — hazırlık içinde çalışacak (ANR yok)");
        return run_loop(event_loop, window, None, extract_step);
    }

    // ── Masaüstü: hazırlık önceden (hızlı; tek blok sorun değil) ──
    #[cfg(not(target_os = "android"))]
    {
        let assets_root = resolve_assets_root();
        platform_log(&format!("olay döngüsü — asset kökü: {assets_root}"));
        let assets = match AssetIndex::load(&assets_root) {
            Ok(a) => {
                platform_log(&format!("asset index: {} dosya", a.len()));
                a
            }
            Err(e) => {
                platform_log(&format!("asset index hatası: {e}"));
                return Err(e.into());
            }
        };
        let strip: StripTexture = load_strip(&assets, "block/water_still.png")?;
        platform_log(&format!("su şeridi: {} kare", strip.frames));
        platform_log(&format!(
            "Craftya hazır | assets: {assets_root} | yarıçap {} chunk (akışlı)",
            CHUNK_RADIUS
        ));

        // GPU init: başarısızsa atlas'ı yeniden kurup bir kez daha dene
        let mut state_opt: Option<State> = None;
        for attempt in 1..=2u32 {
            let atlas = build_atlas(&assets)?;
            match pollster::block_on(State::new(window.clone(), atlas, &strip, &assets)) {
                Ok(s) => {
                    state_opt = Some(s);
                    break;
                }
                Err(e) => {
                    platform_log(&format!("gpu init #{attempt} hatası: {e}"));
                    std::thread::sleep(std::time::Duration::from_millis(700));
                }
            }
        }
        let Some(mut state) = state_opt else {
            platform_log("gpu init tamamen başarısız (2 deneme)");
            return Err("gpu başlatılamadı (2 deneme)".into());
        };
        state.water_frame_count = strip.frames;
        platform_log("state hazır — olay döngüsü çalışıyor");

        return run_loop(event_loop, window, Some(state), None);
    }
}

/// Açılış aşaması (Android önyüklemesi — ANR'sız kademeli init).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BootPhase {
    Extract,
    Load,
    Gpu,
    Ready,
}

/// Ortak olay döngüsü. `pre_state` varsa doğrudan çalışır (masaüstü);
/// yoksa Extract → Load → Gpu aşamalarını `AboutToWait`'te, girdi
/// işleyerek ilerletir (Android: uzun hazırlık blokları ANR tetiklerdi).
fn run_loop(
    event_loop: EventLoop<()>,
    window: Arc<Window>,
    pre_state: Option<State>,
    mut extract_step: Option<Box<dyn FnMut(usize) -> bool>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut state = pre_state;
    // Android'de Surface ancak NativeActivity `Resumed` olduktan sonra hazırdır.
    // GPU/surface kurulumunu önce denemek wgpu'de "underlying handle unavailable" verir.
    let mut resumed = !cfg!(target_os = "android");
    let mut phase = if state.is_some() {
        BootPhase::Ready
    } else if extract_step.is_some() {
        BootPhase::Extract
    } else {
        BootPhase::Load
    };
    let mut assets_slot: Option<AssetIndex> = None;
    let mut strip_slot: Option<StripTexture> = None;
    let mut gpu_attempt: u32 = 1;
    let mut gpu_next_retry = Instant::now();
    let boot_err: std::rc::Rc<std::cell::RefCell<Option<String>>> = Default::default();
    let boot_err_out = boot_err.clone();

    event_loop.run(move |event, elwt| {
        #[cfg(target_os = "android")]
        elwt.set_control_flow(ControlFlow::Poll);
        #[cfg(not(target_os = "android"))]
        elwt.set_control_flow(ControlFlow::Wait);
        match event {
            Event::Resumed => {
                #[cfg(target_os = "android")]
                {
                    resumed = true;
                    platform_log("NativeActivity resumed — surface kullanılabilir");
                }
            }
            Event::Suspended => {
                #[cfg(target_os = "android")]
                {
                    resumed = false;
                    platform_log("NativeActivity suspended");
                }
            }
            Event::WindowEvent { window_id, event } => {
                if window_id != window.id() {
                    return;
                }
                match event {
                    WindowEvent::CloseRequested => elwt.exit(),
                    WindowEvent::Resized(size) => {
                        if let Some(st) = state.as_mut() {
                            st.resize(size.width, size.height);
                        }
                    }
                    WindowEvent::KeyboardInput {
                        event:
                            KeyEvent {
                                physical_key: PhysicalKey::Code(code),
                                state: key_state,
                                ..
                            },
                        ..
                    } => {
                        if let Some(st) = state.as_mut() {
                            if code == KeyCode::Escape && key_state == ElementState::Pressed {
                                if st.screen != AppScreen::Game {
                                    st.key(code, key_state);
                                } else {
                                    st.grabbed = false;
                                    let _ = window.set_cursor_grab(CursorGrabMode::None);
                                    window.set_cursor_visible(true);
                                }
                            } else {
                                st.key(code, key_state);
                            }
                        }
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        if let Some(st) = state.as_mut() {
                            let sf = window.scale_factor();
                            st.cursor_pos = (position.x / sf, position.y / sf);
                        }
                    }
                    WindowEvent::MouseInput {
                        state: btn_state,
                        button,
                        ..
                    } => {
                        let Some(st) = state.as_mut() else {
                            return;
                        };
                        if st.screen != AppScreen::Game {
                            if btn_state == ElementState::Pressed && button == MouseButton::Left {
                                let sf = window.scale_factor() as f32;
                                let size = window.inner_size();
                                let (cx, cy) = st.cursor_pos;
                                st.menu_action_at(
                                    cx as f32,
                                    cy as f32,
                                    size.width as f32 / sf,
                                    size.height as f32 / sf,
                                );
                            }
                            return;
                        }
                        if btn_state == ElementState::Pressed && !st.grabbed {
                            st.grabbed = true;
                            let _ = window
                                .set_cursor_grab(CursorGrabMode::Confined)
                                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Locked));
                            window.set_cursor_visible(false);
                            return;
                        }
                        if st.grabbed {
                            match (btn_state, button) {
                                // Sol basılı tut = kırma (ilerleme update'te)
                                (ElementState::Pressed, MouseButton::Left) => {
                                    st.mouse_break = true;
                                }
                                (ElementState::Released, MouseButton::Left) => {
                                    st.mouse_break = false;
                                }
                                (ElementState::Pressed, MouseButton::Right) => st.place_block(),
                                _ => {}
                            }
                        }
                    }
                    WindowEvent::MouseWheel { delta, .. } => {
                        let dy = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y,
                            MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                        };
                        if let Some(st) = state.as_mut() {
                            st.scroll(dy);
                        }
                    }
                    WindowEvent::Touch(touch) => {
                        if let Some(st) = state.as_mut() {
                            st.touch_event(&touch);
                        }
                    }
                    WindowEvent::RedrawRequested => {
                        if let Some(st) = state.as_mut() {
                            st.update();
                            if let Err(e) = st.render() {
                                st.on_render_error(&e);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::DeviceEvent {
                event: DeviceEvent::MouseMotion { delta },
                ..
            } => {
                if let Some(st) = state.as_mut() {
                    st.mouse(delta.0 as f32, delta.1 as f32);
                }
            }
            Event::AboutToWait => {
                // Android önyüklemesi: hazırlık aşamaları girdi arasında ilerler.
                if phase != BootPhase::Ready {
                    match phase {
                        BootPhase::Extract => {
                            let done = match extract_step.as_deref_mut() {
                                Some(step) => step(400),
                                None => true,
                            };
                            if done {
                                platform_log("çıkarma tamam — asset index");
                                phase = BootPhase::Load;
                            }
                        }
                        BootPhase::Load => {
                            let root = resolve_assets_root();
                            match AssetIndex::load(&root) {
                                Ok(a) => {
                                    platform_log(&format!("asset index: {} dosya", a.len()));
                                    match load_strip(&a, "block/water_still.png") {
                                        Ok(s) => {
                                            platform_log(&format!("su şeridi: {} kare", s.frames));
                                            assets_slot = Some(a);
                                            strip_slot = Some(s);
                                            phase = BootPhase::Gpu;
                                            gpu_next_retry = Instant::now();
                                        }
                                        Err(e) => {
                                            *boot_err.borrow_mut() = Some(format!("şerit: {e}"));
                                            elwt.exit();
                                        }
                                    }
                                }
                                Err(e) => {
                                    *boot_err.borrow_mut() = Some(format!("asset index: {e}"));
                                    elwt.exit();
                                }
                            }
                        }
                        BootPhase::Gpu => {
                            if resumed && Instant::now() >= gpu_next_retry {
                                let Some(assets) = assets_slot.as_ref() else {
                                    return;
                                };
                                let Some(strip) = strip_slot.as_ref() else {
                                    return;
                                };
                                match build_atlas(assets) {
                                    Ok(atlas) => match pollster::block_on(State::new(
                                        window.clone(),
                                        atlas,
                                        strip,
                                        assets,
                                    )) {
                                        Ok(mut s) => {
                                            s.water_frame_count = strip.frames;
                                            platform_log(&format!(
                                                "state hazır (gpu #{gpu_attempt})"
                                            ));
                                            state = Some(s);
                                            phase = BootPhase::Ready;
                                        }
                                        Err(e) => {
                                            platform_log(&format!(
                                                "gpu init #{gpu_attempt}: {e}"
                                            ));
                                            gpu_attempt += 1;
                                            if gpu_attempt > 2 {
                                                *boot_err.borrow_mut() =
                                                    Some(format!("gpu başlatılamadı: {e}"));
                                                elwt.exit();
                                            } else {
                                                gpu_next_retry = Instant::now()
                                                    + std::time::Duration::from_millis(800);
                                            }
                                        }
                                    },
                                    Err(e) => {
                                        *boot_err.borrow_mut() = Some(format!("atlas: {e}"));
                                        elwt.exit();
                                    }
                                }
                            }
                        }
                        BootPhase::Ready => {}
                    }
                    window.request_redraw();
                    return;
                }
                window.request_redraw();
            }
            _ => {}
        }
    })?;

    if let Some(e) = boot_err_out.borrow_mut().take() {
        platform_log(&format!("önyükleme hatası: {e}"));
        return Err(e.into());
    }
    Ok(())
}

/// Android NativeActivity girişi — android-activity sözleşmesi (M8).
/// `libcraftya_render.so` bu sembolü arar; event loop `android_app` ile kurulur.
///
/// Tüm gövde panic hook + catch_unwind ile korumalı: wgpu validation
/// panikleri dahil her şey craftya.log'a yazılır, süreç düzgün kapanır
/// (FFI üzerinden unwind = abort yerine temiz çıkış).
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    crate::android_assets::init_log(&app);
    install_panic_hook();
    platform_log("android_main başladı");

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        android_main_inner(app)
    }));
    match result {
        Ok(Ok(())) => platform_log("çıkış tamam"),
        Ok(Err(e)) => platform_log(&format!("önyükleme hatası: {e}")),
        Err(panic) => {
            platform_log(&format!("CRASH (panic): {}", panic_payload(&panic)));
        }
    }
}

#[cfg(target_os = "android")]
fn panic_payload(p: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "bilinmeyen panic".to_string()
    }
}

/// Panikleri craftya.log'a da yaz (logcat'e ek olarak — kullanıcı dosyayı
/// Android/data'tan gönderebilsin diye).
#[cfg(target_os = "android")]
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let payload = info.payload();
        let msg = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "bilinmeyen panic".to_string());
        let loc = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        crate::app::platform_log(&format!("PANIC: {msg} @ {loc}"));
    }));
}

#[cfg(target_os = "android")]
fn android_main_inner(
    app: android_activity::AndroidApp,
) -> Result<(), Box<dyn std::error::Error>> {
    // Hazırlık (dizinler + hazır kontrolü) hızlı; dosya çıkarımı loop içinde
    let mut extractor = crate::android_assets::Extractor::begin(app.clone());
    platform_log("event loop kuruluyor…");
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let event_loop = winit::event_loop::EventLoopBuilder::new()
        .with_android_app(app)
        .build()
        .map_err(|e| format!("event loop: {e}"))?;
    let step = move |budget: usize| extractor.step(budget);
    let extract_step: Option<Box<dyn FnMut(usize) -> bool>> = Some(Box::new(step));
    pollster::block_on(run_with_event_loop(event_loop, extract_step))?;
    Ok(())
}
