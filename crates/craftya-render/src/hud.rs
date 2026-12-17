//! 2D HUD (M8c): renkli dikdörtgenler + `font/ascii.png` bitmap metin +
//! GUI sprite'ları (hotbar, seçim). Tamamen oyunun içine gömülü — pencere
//! başlığına bağımlı değil. Yerleşim mantıksal piksel, sol-üst köken.

use craftya_assets::{decode_png, AssetIndex};

/// Sol-üst kökenli mantıksal dikdörtgen.
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rgba: [f32; 4],
}

/// Anti-aliased rounded panel/button with a simple vertical color blend.
#[derive(Clone, Copy, Debug)]
pub struct RoundedRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
    pub top: [f32; 4],
    pub bottom: [f32; 4],
}

/// Sprite dokusu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tex {
    Font,
    Hotbar,
    Selection,
    /// Dünya atlası — hotbar eşya ikonları (`uv` alanı zorunlu).
    Atlas,
    HeartContainer,
    HeartFull,
    HeartHalf,
    FoodFull,
}

/// Sprite: tam doku veya tek glif (`glyph` Some ise Font hücresi).
/// `uv` Some ise sprite, atlas içinde `[u0,v0,u1,v1]` bölgesini gösterir.
#[derive(Clone, Copy, Debug)]
pub struct Sprite {
    pub tex: Tex,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rgba: [f32; 4],
    pub glyph: Option<u8>,
    pub uv: Option<[f32; 4]>,
}

const RECT_SHADER: &str = r#"
struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) local: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) radius: f32,
    @location(4) color_top: vec4<f32>,
    @location(5) color_bottom: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) radius: f32,
    @location(3) color_top: vec4<f32>,
    @location(4) color_bottom: vec4<f32>,
};
@vertex fn vs(in: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = vec4<f32>(in.pos, 0.0, 1.0);
    o.local = in.local;
    o.size = in.size;
    o.radius = in.radius;
    o.color_top = in.color_top;
    o.color_bottom = in.color_bottom;
    return o;
}
@fragment fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let half_size = in.size * 0.5;
    let q = abs(in.local - half_size) - (half_size - vec2<f32>(in.radius));
    let sdf = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - in.radius;
    let aa = max(fwidth(sdf), 0.001);
    let coverage = 1.0 - smoothstep(-aa, aa, sdf);
    let color = mix(in.color_top, in.color_bottom, clamp(in.local.y / max(in.size.y, 1.0), 0.0, 1.0));
    return vec4<f32>(color.rgb, color.a * coverage);
}
"#;

const SPRITE_SHADER: &str = r#"
struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};
@vertex fn vs(in: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = vec4<f32>(in.pos, 0.0, 1.0);
    o.uv = in.uv;
    o.color = in.color;
    return o;
}
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
@fragment fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(t, s, in.uv);
    return vec4<f32>(c.rgb * in.color.rgb, c.a * in.color.a);
}
"#;

const MAX_RECTS: usize = 512;
const MAX_SPRITES: usize = 1024;
/// ascii.png 256×256 → 16×16 ızgara, hücre 16 px.
const FONT_CELL: f32 = 16.0;

pub struct Hud {
    rect_pipeline: wgpu::RenderPipeline,
    sprite_pipeline: wgpu::RenderPipeline,
    font_bg: wgpu::BindGroup,
    hotbar_bg: wgpu::BindGroup,
    sel_bg: wgpu::BindGroup,
    atlas_bg: wgpu::BindGroup,
    heart_container_bg: wgpu::BindGroup,
    heart_full_bg: wgpu::BindGroup,
    heart_half_bg: wgpu::BindGroup,
    food_full_bg: wgpu::BindGroup,
    rect_buf: wgpu::Buffer,
    sprite_buf: wgpu::Buffer,
    /// Doğal boyutlar (yerleşim hesabı için).
    pub hotbar_w: u32,
    pub hotbar_h: u32,
    pub sel_w: u32,
    pub sel_h: u32,
}

fn make_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    let stride = ((width * 4 + 255) / 256) * 256;
    let mut padded = vec![0u8; (stride * height) as usize];
    for y in 0..height {
        let src = (y * width * 4) as usize;
        let dst = (y * stride) as usize;
        padded[dst..dst + (width * 4) as usize]
            .copy_from_slice(&rgba[src..src + (width * 4) as usize]);
    }
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("hud-tex"),
        size: wgpu::Extent3d {
            width,
            height,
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
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    tex.create_view(&Default::default())
}

fn load_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    assets: &AssetIndex,
    key: &str,
) -> Result<wgpu::TextureView, String> {
    let bytes = assets
        .read_bytes(key)
        .map_err(|e| format!("hud okunamadı {key}: {e}"))?;
    let img = decode_png(&bytes).map_err(|e| format!("hud çözümlenemedi {key}: {e}"))?;
    Ok(make_texture(device, queue, &img.rgba, img.width, img.height))
}

impl Hud {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets: &AssetIndex,
        atlas_view: &wgpu::TextureView,
        atlas_sampler: &wgpu::Sampler,
    ) -> Result<Hud, String> {
        // ── Dokular ──
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hud-sprite-bgl"),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("hud-sampler"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let mk_bg = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("hud-bg"),
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            })
        };
        let font_view = load_view(device, queue, assets, "font/ascii.png")?;
        let hotbar_view = load_view(device, queue, assets, "gui/sprites/hud/hotbar.png")?;
        let sel_view = load_view(
            device,
            queue,
            assets,
            "gui/sprites/hud/hotbar_selection.png",
        )?;
        let heart_container_view =
            load_view(device, queue, assets, "gui/sprites/hud/heart/container.png")?;
        let heart_full_view = load_view(device, queue, assets, "gui/sprites/hud/heart/full.png")?;
        let heart_half_view = load_view(device, queue, assets, "gui/sprites/hud/heart/half.png")?;
        let food_full_view = load_view(device, queue, assets, "gui/sprites/hud/food_full.png")?;
        let font_bg = mk_bg(&font_view);
        let hotbar_bg = mk_bg(&hotbar_view);
        let sel_bg = mk_bg(&sel_view);
        let heart_container_bg = mk_bg(&heart_container_view);
        let heart_full_bg = mk_bg(&heart_full_view);
        let heart_half_bg = mk_bg(&heart_half_view);
        let food_full_bg = mk_bg(&food_full_view);
        // Dünya atlası (eşya ikonları) — State'in atlas dokusunu paylaşır.
        let atlas_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hud-atlas-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(atlas_sampler),
                },
            ],
        });

        // Doğal boyutlar (sprite yükleyiciden yeniden okumak yerine sakla)
        let hb_bytes = assets
            .read_bytes("gui/sprites/hud/hotbar.png")
            .map_err(|e| e.to_string())?;
        let hb_img = decode_png(&hb_bytes).map_err(|e| e.to_string())?;
        let sel_bytes = assets
            .read_bytes("gui/sprites/hud/hotbar_selection.png")
            .map_err(|e| e.to_string())?;
        let sel_img = decode_png(&sel_bytes).map_err(|e| e.to_string())?;

        // ── Pipeline'lar ──
        let rect_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hud-rect"),
            source: wgpu::ShaderSource::Wgsl(RECT_SHADER.into()),
        });
        let sprite_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hud-sprite"),
            source: wgpu::ShaderSource::Wgsl(SPRITE_SHADER.into()),
        });
        let rect_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hud-rect-pl"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });
        let sprite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hud-sprite-pl"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });
        let blend = wgpu::BlendState::ALPHA_BLENDING;
        let target = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(blend),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let rect_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud-rect"),
            layout: Some(&rect_layout),
            vertex: wgpu::VertexState {
                module: &rect_shader,
                entry_point: "vs",
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 60, // pos2 + local2 + size2 + radius + colors2x4
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32x2,
                        2 => Float32x2,
                        3 => Float32,
                        4 => Float32x4,
                        5 => Float32x4
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &rect_shader,
                entry_point: "fs",
                targets: &target,
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });
        let sprite_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud-sprite"),
            layout: Some(&sprite_layout),
            vertex: wgpu::VertexState {
                module: &sprite_shader,
                entry_point: "vs",
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 32, // vec2 + vec2 + vec4
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32x2,
                        2 => Float32x4
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &sprite_shader,
                entry_point: "fs",
                targets: &target,
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });

        let rect_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hud-rect-buf"),
            size: (MAX_RECTS * 6 * 60) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sprite_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hud-sprite-buf"),
            size: (MAX_SPRITES * 6 * 32) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Hud {
            rect_pipeline,
            sprite_pipeline,
            font_bg,
            hotbar_bg,
            sel_bg,
            atlas_bg,
            heart_container_bg,
            heart_full_bg,
            heart_half_bg,
            food_full_bg,
            rect_buf,
            sprite_buf,
            hotbar_w: hb_img.width,
            hotbar_h: hb_img.height,
            sel_w: sel_img.width,
            sel_h: sel_img.height,
        })
    }

    /// Çizim listelerini üretip HUD geçişini encoder'a ekler.
    /// `vw/vh` mantıksal görünüm boyutu.
    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        queue: &wgpu::Queue,
        vw: f32,
        vh: f32,
        rects: &[Rect],
        rounded: &[RoundedRect],
        sprites: &[Sprite],
    ) {
        if rects.is_empty() && rounded.is_empty() && sprites.is_empty() {
            return;
        }
        // NDC'ye çevir: x' = x/vw*2-1, y' = 1-y/vh*2
        let rect_count = rects.len().min(MAX_RECTS);
        let rounded_count = rounded.len().min(MAX_RECTS - rect_count);
        let shape_count = rect_count + rounded_count;
        let mut rdata: Vec<f32> = Vec::with_capacity(shape_count * 6 * 15);
        let ndc = |x: f32, y: f32| -> (f32, f32) {
            (x / vw * 2.0 - 1.0, 1.0 - y / vh * 2.0)
        };
        let corners = [
            (0.0, 0.0),
            (1.0, 0.0),
            (0.0, 1.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 1.0),
        ];
        for r in rects.iter().take(rect_count) {
            for (u, v) in corners {
                let (px, py) = ndc(r.x + r.w * u, r.y + r.h * v);
                rdata.extend_from_slice(&[
                    px,
                    py,
                    r.w * u,
                    r.h * v,
                    r.w,
                    r.h,
                    0.0,
                ]);
                rdata.extend_from_slice(&r.rgba);
                rdata.extend_from_slice(&r.rgba);
            }
        }
        for r in rounded.iter().take(rounded_count) {
            for (u, v) in corners {
                let (px, py) = ndc(r.x + r.w * u, r.y + r.h * v);
                rdata.extend_from_slice(&[
                    px,
                    py,
                    r.w * u,
                    r.h * v,
                    r.w,
                    r.h,
                    r.radius.min(r.w * 0.5).min(r.h * 0.5),
                ]);
                rdata.extend_from_slice(&r.top);
                rdata.extend_from_slice(&r.bottom);
            }
        }
        if !rdata.is_empty() {
            queue.write_buffer(&self.rect_buf, 0, bytemuck::cast_slice(&rdata));
        }

        let mut sdata: Vec<f32> = Vec::with_capacity(sprites.len() * 6 * 8);
        let mut count = 0usize;
        for sp in sprites.iter().take(MAX_SPRITES) {
            let (x0, y0) = ndc(sp.x, sp.y);
            let (x1, y1) = ndc(sp.x + sp.w, sp.y + sp.h);
            let (mut u0, mut v0, mut u1, mut v1) = (0.0f32, 0.0f32, 1.0f32, 1.0f32);
            if let Some(uv) = sp.uv {
                (u0, v0, u1, v1) = (uv[0], uv[1], uv[2], uv[3]);
            } else if let Some(code) = sp.glyph {
                let c = (code & 15) as f32 / 16.0;
                let r = ((code >> 4) as f32) / 16.0;
                u0 = c;
                v0 = r;
                u1 = c + 1.0 / 16.0;
                v1 = r + 1.0 / 16.0;
            }
            for (px, py, u, v) in [
                (x0, y0, u0, v0),
                (x1, y0, u1, v0),
                (x0, y1, u0, v1),
                (x1, y0, u1, v0),
                (x1, y1, u1, v1),
                (x0, y1, u0, v1),
            ] {
                sdata.extend_from_slice(&[px, py, u, v]);
                sdata.extend_from_slice(&sp.rgba);
            }
            count += 1;
        }
        if !sdata.is_empty() {
            queue.write_buffer(&self.sprite_buf, 0, bytemuck::cast_slice(&sdata));
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("hud-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        if !rdata.is_empty() {
            pass.set_pipeline(&self.rect_pipeline);
            pass.set_vertex_buffer(0, self.rect_buf.slice(..));
            pass.draw(0..(shape_count * 6) as u32, 0..1);
        }
        if !sdata.is_empty() {
            pass.set_pipeline(&self.sprite_pipeline);
            pass.set_vertex_buffer(0, self.sprite_buf.slice(..));
            // Doku değişimlerini grupla: önce tek doku akışı — basit yaklaşım:
            // sprite listesi uygulama tarafından doku sırasına göre kurulur;
            // burada değişen bg'i bağlayıp çiziyoruz.
            let mut i = 0usize;
            let n = count.min(MAX_SPRITES);
            while i < n {
                let tex = sprites[i].tex;
                let bg = match tex {
                    Tex::Font => &self.font_bg,
                    Tex::Hotbar => &self.hotbar_bg,
                    Tex::Selection => &self.sel_bg,
                    Tex::Atlas => &self.atlas_bg,
                    Tex::HeartContainer => &self.heart_container_bg,
                    Tex::HeartFull => &self.heart_full_bg,
                    Tex::HeartHalf => &self.heart_half_bg,
                    Tex::FoodFull => &self.food_full_bg,
                };
                pass.set_bind_group(0, bg, &[]);
                let mut j = i;
                while j < n && sprites[j].tex == tex {
                    j += 1;
                }
                pass.draw((i * 6) as u32..(j * 6) as u32, 0..1);
                i = j;
            }
        }
    }
}

/// Metni glif sprite'larına çevirir (ascii.png 16×16 hücre, kare ilerleme).
pub fn text_sprites(
    s: &str,
    x: f32,
    y: f32,
    size: f32,
    rgba: [f32; 4],
    out: &mut Vec<Sprite>,
) {
    let mut cx = x;
    for ch in s.chars() {
        let code = if ch.is_ascii() { ch as u8 } else { b'?' };
        out.push(Sprite {
            tex: Tex::Font,
            x: cx,
            y,
            w: size,
            h: size,
            rgba,
            glyph: Some(code),
            uv: None,
        });
        cx += size;
    }
}

/// Metin genişliği (kare ilerleme).
pub fn text_width(s: &str, size: f32) -> f32 {
    s.chars().count() as f32 * size
}

/// Font hücresi (glif kutusu) pikseli.
pub const FONT_GLYPH_PX: f32 = FONT_CELL;
