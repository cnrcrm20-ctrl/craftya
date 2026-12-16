//! Blok state → doku dosyası eşlemesi + texture atlası üretimi.

use std::collections::HashMap;

use craftya_assets::{decode_png, resample_nearest, AssetIndex, PngImage};

/// Atlas karo boyutu (piksel).
pub const TILE: u32 = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FaceClass {
    Top,
    Side,
    Bottom,
}

/// State id → assets/ içindeki doku anahtarı.
/// Id'ler BlockRegistry::skeleton ile eşleşir (placeholder id'ler dahil).
pub fn texture_key(state: u16, class: FaceClass) -> &'static str {
    match state {
        1 => "block/stone.png",
        2 => "block/granite.png",
        4 => "block/dirt.png",
        8 => match class {
            FaceClass::Top => "block/grass_block_top.png",
            FaceClass::Bottom => "block/dirt.png",
            FaceClass::Side => "block/grass_block_side.png",
        },
        14 => "block/cobblestone.png",
        15 => "block/oak_planks.png",
        33 => "block/bedrock.png",
        9994 => "block/glass.png",
        9995 => match class {
            FaceClass::Top => "block/crafting_table_top.png",
            FaceClass::Side => "block/crafting_table_front.png",
            FaceClass::Bottom => "block/crafting_table_side.png",
        },
        9996 => "block/oak_leaves.png",
        9997 => match class {
            FaceClass::Top | FaceClass::Bottom => "block/oak_log_top.png",
            FaceClass::Side => "block/oak_log.png",
        },
        9998 => "block/sand.png",
        // 9999 (su) atlas'ta değil — ayrı animasyonlu şerit dokusunda.
        _ => "block/stone.png",
    }
}

/// Gerekli tüm state id'leri (atlas için) — su hariç (ayrı şerit).
const STATES: [u16; 11] = [1, 2, 4, 8, 14, 15, 33, 9994, 9995, 9996, 9997, 9998]
    .into_iter()
    .filter(|s| *s != 9999)
    .collect::<Vec<_>>()
    .try_into()
    .unwrap_or([1, 2, 4, 8, 14, 15, 33, 9994, 9995, 9996, 9997, 9998]);

pub struct Atlas {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    rects: HashMap<&'static str, [f32; 4]>,
}

/// Animasyonlu doku şeridi (ör. water_still: 32×1024, 32 kare).
pub struct StripTexture {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub rgba: Vec<u8>,
}

impl Atlas {
    /// Testler için boş atlas (tüm key'ler 0,0–1,1 verir).
    pub fn placeholder() -> Self {
        Self {
            width: 1,
            height: 1,
            rgba: vec![255, 255, 255, 255],
            rects: HashMap::new(),
        }
    }

    pub fn rect(&self, key: &'static str) -> [f32; 4] {
        self.rects.get(key).copied().unwrap_or([0.0, 0.0, 1.0, 1.0])
    }
}

/// State + yüz sınıfı için atlas UV dikdörtgeni (yarım texel içe kırpılmış).
pub fn uv_rect(state: u16, class: FaceClass, atlas: &Atlas) -> [f32; 4] {
    let key = texture_key(state, class);
    let r = atlas.rect(key);
    let du = 0.5 / atlas.width as f32;
    let dv = 0.5 / atlas.height as f32;
    [r[0] + du, r[1] + dv, r[2] - du, r[3] - dv]
}

/// Animasyonlu dokularda (ör. water_still) ilk kareyi al: üstteki kare = width×width.
fn first_frame(img: &PngImage) -> PngImage {
    if img.height <= img.width {
        return img.clone();
    }
    let side = img.width;
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    rgba.extend_from_slice(&img.rgba[..(side * side * 4) as usize]);
    PngImage {
        width: side,
        height: side,
        rgba,
    }
}

/// Animasyonlu dokuyu TAM şerit olarak yükle (shader kareleri zamanla kaydırır).
pub fn load_strip(assets: &AssetIndex, key: &str) -> Result<StripTexture, String> {
    let bytes = assets
        .read_bytes(key)
        .map_err(|e| format!("şerit okunamadı {key}: {e}"))?;
    let img = decode_png(&bytes).map_err(|e| format!("şerit çözümlenemedi {key}: {e}"))?;
    if img.width == 0 || img.height % img.width != 0 {
        return Err(format!("{key}: dikey kare şeridi değil"));
    }
    Ok(StripTexture {
        frames: img.height / img.width,
        width: img.width,
        height: img.height,
        rgba: img.rgba,
    })
}

/// `assets/` içindeki dokulardan atlas üretir.
/// Her doku TILE×TILE'a en yakın komşu ile ölçeklenir, ızgaraya dizilir.
pub fn build_atlas(assets: &AssetIndex) -> Result<Atlas, String> {
    let mut keys: Vec<&'static str> = Vec::new();
    for &s in STATES.iter() {
        for class in [FaceClass::Top, FaceClass::Side, FaceClass::Bottom] {
            let k = texture_key(s, class);
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }

    let mut tiles: Vec<PngImage> = Vec::with_capacity(keys.len());
    for &k in keys.iter() {
        let bytes = assets
            .read_bytes(k)
            .map_err(|e| format!("doku okunamadı {k}: {e}"))?;
        let img = decode_png(&bytes).map_err(|e| format!("doku çözümlenemedi {k}: {e}"))?;
        let frame = first_frame(&img);
        tiles.push(resample_nearest(&frame, TILE));
    }

    let n = tiles.len() as u32;
    let cols = (n as f64).sqrt().ceil() as u32;
    let rows = n.div_ceil(cols);
    let width = cols * TILE;
    let height = rows * TILE;
    let mut rgba = vec![0u8; (width * height * 4) as usize];

    let mut rects = HashMap::new();
    for (i, tile) in tiles.iter().enumerate() {
        let col = i as u32 % cols;
        let row = i as u32 / cols;
        for y in 0..TILE {
            let src = (y * TILE * 4) as usize;
            let dst = (((row * TILE + y) * width + col * TILE) * 4) as usize;
            rgba[dst..dst + (TILE * 4) as usize]
                .copy_from_slice(&tile.rgba[src..src + (TILE * 4) as usize]);
        }
        let u0 = col as f32 * TILE as f32 / width as f32;
        let v0 = row as f32 * TILE as f32 / height as f32;
        let u1 = (col + 1) as f32 * TILE as f32 / width as f32;
        let v1 = (row + 1) as f32 * TILE as f32 / height as f32;
        rects.insert(keys[i], [u0, v0, u1, v1]);
    }

    Ok(Atlas {
        width,
        height,
        rgba,
        rects,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_keys_cover_all_states() {
        for &s in STATES.iter() {
            for class in [FaceClass::Top, FaceClass::Side, FaceClass::Bottom] {
                let k = texture_key(s, class);
                assert!(!k.is_empty());
                assert!(k.starts_with("block/"), "assets/ anahtarı block/ ile: {k}");
            }
        }
    }

    #[test]
    fn grass_uses_side_top_split() {
        assert_eq!(
            texture_key(8, FaceClass::Top),
            "block/grass_block_top.png"
        );
        assert_eq!(
            texture_key(8, FaceClass::Side),
            "block/grass_block_side.png"
        );
        assert_eq!(texture_key(8, FaceClass::Bottom), "block/dirt.png");
    }

    #[test]
    fn new_states_have_keys() {
        assert_eq!(
            texture_key(9995, FaceClass::Top),
            "block/crafting_table_top.png"
        );
        assert_eq!(texture_key(9994, FaceClass::Side), "block/glass.png");
    }

    #[test]
    fn placeholder_rect_is_full() {
        let a = Atlas::placeholder();
        assert_eq!(a.rect("block/stone.png"), [0.0, 0.0, 1.0, 1.0]);
    }

    /// Gerçek assets/ ile tam atlas üretimi (CI'da repo içinden okur).
    #[test]
    fn builds_real_atlas_from_assets() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        let assets = AssetIndex::load(root).unwrap();
        assert!(assets.len() > 1000, "texture paketi yüklü olmalı");
        let atlas = build_atlas(&assets).expect("atlas üretilmeli");
        assert!(atlas.width >= 4 * TILE);
        assert!(atlas.height >= 2 * TILE);
        assert_eq!(atlas.rgba.len(), (atlas.width * atlas.height * 4) as usize);
        for &s in STATES.iter() {
            for class in [FaceClass::Top, FaceClass::Side, FaceClass::Bottom] {
                let r = atlas.rect(texture_key(s, class));
                assert!(r[0] < r[2] && r[1] < r[3], "rect geçersiz");
            }
        }
        assert!(atlas.rgba.iter().any(|&b| b < 200), "doku verisi bekleniyor");
    }

    #[test]
    fn water_strip_loads_32_frames() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        let assets = AssetIndex::load(root).unwrap();
        let strip = load_strip(&assets, "block/water_still.png").expect("şerit yüklenmeli");
        assert_eq!(strip.width, 32);
        assert_eq!(strip.frames, 32, "32×1024 → 32 kare");
        assert_eq!(strip.rgba.len(), (32 * 1024 * 4) as usize);
    }

    #[test]
    fn first_frame_crops_animation_strip() {
        let img = PngImage {
            width: 16,
            height: 64, // 4 kare
            rgba: vec![1u8; 16 * 64 * 4],
        };
        let f = first_frame(&img);
        assert_eq!((f.width, f.height), (16, 16));
    }
}
