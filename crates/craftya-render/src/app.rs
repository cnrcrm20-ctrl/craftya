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
use glam::Mat4;
use wgpu::util::DeviceExt;
use winit::event::{DeviceEvent, ElementState, Event, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowBuilder};

use crate::camera::Camera;
use crate::mesh::{build_chunk_meshes, ChunkMeshes, Vertex};
use crate::texture_map::{build_atlas, load_strip, Atlas, StripTexture};

/// Hotbar'daki öğeler (blok state id'leri) — 1-9 tuşları.
const HOTBAR_ITEMS: [u16; 9] = [1, 4, 9998, 14, 15, 9997, 9996, 9994, 9995];

/// Yükleme yarıçapı (chunk): (2·16+1)² = 1089 → 1024+ chunk görüş hedefi (M11).
const CHUNK_RADIUS: i32 = 16;
/// Kare başına akış bütçesi (yeni chunk üretimi).
const STREAM_BUDGET: usize = 6;
/// Açılışta senkron doldurulacak chunk sayısı (hızlı ilk görüntü).
const INITIAL_FILL: usize = 49;

const SHADER: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    time: f32,
    frames: f32,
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
        let frame = floor(mod(u.time * 8.0, u.frames));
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
    return vec4<f32>(c.rgb * in.light, 1.0);
}
"#;

fn resolve_assets_root() -> String {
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

/// Chunk başına GPU tamponları (M11: parçacıklı çizim — tüm dünya tek mesh değil).
struct ChunkGpu {
    vb_opaque: wgpu::Buffer,
    ib_opaque: wgpu::Buffer,
    n_opaque: u32,
    vb_water: wgpu::Buffer,
    ib_water: wgpu::Buffer,
    n_water: u32,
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
        }
    }
}

struct State {
    window: Arc<Window>,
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
}

/// Tuş seti (std HashSet yerine yer tutucu — sadece contains/insert/remove).
type HashSet_ = std::collections::HashSet<KeyCode>;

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
            format: wgpu::TextureFormat::Depth32Float,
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

fn write_uniform(queue: &wgpu::Queue, buf: &wgpu::Buffer, vp: Mat4, time: f32, frames: f32) {
    let mut data = [0f32; 20];
    data[..16].copy_from_slice(&vp.to_cols_array());
    data[16] = time;
    data[17] = frames;
    queue.write_buffer(buf, 0, bytemuck::cast_slice(&data));
}

impl State {
    async fn new(
        window: Arc<Window>,
        atlas: Atlas,
        strip: &StripTexture,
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
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: None,
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                },
                None,
            )
            .await
            .map_err(|e| format!("device: {e}"))?;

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
                visibility: wgpu::ShaderStages::VERTEX,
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
                    format: wgpu::TextureFormat::Depth32Float,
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

        Ok(State {
            window,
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
            camera: Camera::new(glam::Vec3::new(0.0, 90.0, 40.0)),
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
        })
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
        match state {
            ElementState::Pressed => {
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
        let dt = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();

        // M11: frame başına chunk akışı (bütçe: STREAM_BUDGET)
        self.stream_chunks();

        let speed = 24.0 * dt;
        if self.keys.contains(&KeyCode::KeyW) {
            self.camera.move_forward(speed);
        }
        if self.keys.contains(&KeyCode::KeyS) {
            self.camera.move_forward(-speed);
        }
        if self.keys.contains(&KeyCode::KeyD) {
            self.camera.move_strafe(speed);
        }
        if self.keys.contains(&KeyCode::KeyA) {
            self.camera.move_strafe(-speed);
        }
        if self.keys.contains(&KeyCode::Space) {
            self.camera.move_up(speed);
        }
        if self.keys.contains(&KeyCode::ShiftLeft) {
            self.camera.move_up(-speed);
        }

        // FPS + durum çubuğu (0.5 sn'de bir)
        self.fps_frames += 1;
        let elapsed = self.fps_last.elapsed().as_secs_f32();
        if elapsed >= 0.5 {
            let fps = (self.fps_frames as f32 / elapsed) as u32;
            self.window.set_title(&format!(
                "Craftya | {} FPS | chunk {}/{} | slot {} | WASD uçuş, sol tık kır, sağ tık koy",
                fps,
                self.manager.loaded_count(),
                self.manager.desired_count(),
                self.inventory.selected + 1
            ));
            self.fps_frames = 0;
            self.fps_last = Instant::now();
        }
    }

    fn render(&mut self) -> Result<(), String> {
        let frame = self
            .surface
            .get_current_texture()
            .map_err(|e| format!("swapchain: {e}"))?;
        let view = frame.texture.create_view(&Default::default());

        let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
        let vp = self.camera.view_proj(aspect);
        let time = self.started.elapsed().as_secs_f32();
        write_uniform(&self.queue, &self.uniform_opaque, vp, 0.0, 0.0);
        write_uniform(
            &self.queue,
            &self.uniform_water,
            vp,
            time,
            self.water_frames(),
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
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.53,
                            g: 0.81,
                            b: 0.92,
                            a: 1.0,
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
            // Parçacıklı çizim: chunk başına tek draw (M11)
            for g in self.chunk_gpu.values() {
                if g.n_opaque == 0 {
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
                if g.n_water == 0 {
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
        self.queue.submit(Some(encoder.finish()));
        frame.present();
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
    let event_loop = EventLoop::new()?;
    run_with_event_loop(event_loop).await
}

/// Ortak olay döngüsü gövdesi — masaüstü `run_app` ve Android `android_main` paylaşır.
async fn run_with_event_loop(event_loop: EventLoop<()>) -> Result<(), Box<dyn std::error::Error>> {
    let window = Arc::new(
        WindowBuilder::new()
            .with_title("Craftya")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0))
            .build(&event_loop)?,
    );

    let assets_root = resolve_assets_root();
    let assets = AssetIndex::load(&assets_root)?;
    let atlas = build_atlas(&assets)?;
    let strip: StripTexture = load_strip(&assets, "block/water_still.png")?;
    println!(
        "Craftya hazır | assets: {} | su kareleri: {} | yarıçap {} chunk (akışlı)",
        assets_root, strip.frames, CHUNK_RADIUS
    );

    let mut state = pollster::block_on(State::new(window.clone(), atlas, &strip))?;
    state.water_frame_count = strip.frames;

    event_loop.run(move |event, elwt| {
        elwt.set_control_flow(ControlFlow::Wait);
        match event {
            Event::WindowEvent { window_id, event } => {
                if window_id != window.id() {
                    return;
                }
                match event {
                    WindowEvent::CloseRequested => elwt.exit(),
                    WindowEvent::Resized(size) => state.resize(size.width, size.height),
                    WindowEvent::KeyboardInput {
                        event:
                            KeyEvent {
                                physical_key: PhysicalKey::Code(code),
                                state: key_state,
                                ..
                            },
                        ..
                    } => {
                        if code == KeyCode::Escape && key_state == ElementState::Pressed {
                            state.grabbed = false;
                            let _ = window.set_cursor_grab(CursorGrabMode::None);
                            window.set_cursor_visible(true);
                        } else {
                            state.key(code, key_state);
                        }
                    }
                    WindowEvent::MouseInput { state: btn_state, button, .. } => {
                        if btn_state == ElementState::Pressed && !state.grabbed {
                            state.grabbed = true;
                            let _ = window
                                .set_cursor_grab(CursorGrabMode::Confined)
                                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Locked));
                            window.set_cursor_visible(false);
                            return;
                        }
                        if btn_state == ElementState::Pressed && state.grabbed {
                            match button {
                                MouseButton::Left => state.break_block(),
                                MouseButton::Right => state.place_block(),
                                _ => {}
                            }
                        }
                    }
                    WindowEvent::MouseWheel { delta, .. } => {
                        let dy = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y,
                            MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                        };
                        state.scroll(dy);
                    }
                    WindowEvent::RedrawRequested => {
                        state.update();
                        if let Err(e) = state.render() {
                            eprintln!("render hatası: {e}");
                        }
                    }
                    _ => {}
                }
            }
            Event::DeviceEvent {
                event: DeviceEvent::MouseMotion { delta },
                ..
            } => state.mouse(delta.0 as f32, delta.1 as f32),
            Event::AboutToWait => window.request_redraw(),
            _ => {}
        }
    })?;

    Ok(())
}

/// Android NativeActivity girişi — android-activity sözleşmesi (M8).
/// `libcraftya_render.so` bu sembolü arar; event loop `android_app` ile kurulur.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let event_loop = winit::event_loop::EventLoopBuilder::new()
        .with_android_app(app)
        .build()
        .expect("event loop kurulamadı");
    if let Err(e) = pollster::block_on(run_with_event_loop(event_loop)) {
        eprintln!("craftya android hatası: {e}");
    }
}
