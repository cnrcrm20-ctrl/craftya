//! PNG çözücü — 8 bit, non-interlaced, renk tipleri 0/2/3/4/6.
//!
//! Inflate'i craftya-protocol'den alır (kendi DEFLATE'imiz). CRC32
//! doğrulanmaz (sert dosyalarda gereksiz); boyut/imza/başlık doğrulanır.

use std::fmt;

use craftya_protocol::deflate::zlib_decompress;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PngImage {
    pub width: u32,
    pub height: u32,
    /// RGBA8, satır satır (width * 4 bayt/satır).
    pub rgba: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PngError {
    NotPng,
    BadHeader,
    Unsupported(&'static str),
    Truncated,
    Inflate(String),
    Filter(u8),
    MissingPalette,
}

impl fmt::Display for PngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PngError::NotPng => write!(f, "PNG imzası yok"),
            PngError::BadHeader => write!(f, "geçersiz IHDR"),
            PngError::Unsupported(m) => write!(f, "desteklenmeyen PNG: {m}"),
            PngError::Truncated => write!(f, "PNG kesik"),
            PngError::Inflate(e) => write!(f, "inflate: {e}"),
            PngError::Filter(b) => write!(f, "bilinmeyen filtre {b}"),
            PngError::MissingPalette => write!(f, "PLTE eksik"),
        }
    }
}

impl std::error::Error for PngError {}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let pa = (p - a as i32).abs();
    let pb = (p - b as i32).abs();
    let pc = (p - c as i32).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// PNG baytlarını RGBA8'e çözer.
pub fn decode_png(bytes: &[u8]) -> Result<PngImage, PngError> {
    if bytes.len() < 8 || bytes[..8] != [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'] {
        return Err(PngError::NotPng);
    }

    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut interlace = 0u8;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut saw_ihdr = false;

    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let typ = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(len)
            .filter(|&e| e <= bytes.len())
            .ok_or(PngError::Truncated)?;
        let data = &bytes[data_start..data_end];
        pos = data_end + 4; // CRC atla

        match typ {
            b"IHDR" => {
                if len != 13 {
                    return Err(PngError::BadHeader);
                }
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                bit_depth = data[8];
                color_type = data[9];
                interlace = data[12];
                saw_ihdr = true;
                if data[10] != 0 || data[11] != 0 {
                    return Err(PngError::Unsupported("sıkıştırma/filtre"));
                }
            }
            b"PLTE" => {
                palette = data.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            }
            b"tRNS" => trns = data.to_vec(),
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
    }

    if !saw_ihdr {
        return Err(PngError::BadHeader);
    }
    if width == 0 || height == 0 {
        return Err(PngError::BadHeader);
    }
    if bit_depth != 8 {
        return Err(PngError::Unsupported("bit derinliği 8 dışı"));
    }
    if interlace != 0 {
        return Err(PngError::Unsupported("interlaced"));
    }
    let channels = match color_type {
        0 => 1usize, // gri
        2 => 3,      // rgb
        3 => 1,      // palet indeksi
        4 => 2,      // gri + alfa
        6 => 4,      // rgba
        _ => return Err(PngError::Unsupported("renk tipi")),
    };

    let raw = zlib_decompress(&idat).map_err(|e| PngError::Inflate(e.to_string()))?;
    let stride = width as usize * channels;
    let expected = (stride + 1) * height as usize;
    if raw.len() < expected {
        return Err(PngError::Truncated);
    }

    // Filtreleri kaldır (bağımsız satırlar: filtre baytı + veri).
    let mut pixels = vec![0u8; stride * height as usize];
    let bpp = channels;
    for y in 0..height as usize {
        let filter = raw[y * (stride + 1)];
        let src = &raw[y * (stride + 1) + 1..y * (stride + 1) + 1 + stride];
        let dst_start = y * stride;
        for x in 0..stride {
            let a = if x >= bpp { pixels[dst_start + x - bpp] } else { 0 };
            let b = if y > 0 { pixels[dst_start + x - stride] } else { 0 };
            let c = if y > 0 && x >= bpp {
                pixels[dst_start + x - stride - bpp]
            } else {
                0
            };
            let v = match filter {
                0 => src[x],
                1 => src[x].wrapping_add(a),
                2 => src[x].wrapping_add(b),
                3 => src[x].wrapping_add(((a as u16 + b as u16) / 2) as u8),
                4 => src[x].wrapping_add(paeth(a, b, c)),
                f => return Err(PngError::Filter(f)),
            };
            pixels[dst_start + x] = v;
        }
    }

    // RGBA'ya genişlet
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    match color_type {
        6 => rgba.extend_from_slice(&pixels),
        2 => {
            for px in pixels.chunks_exact(3) {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        0 => {
            for &g in &pixels {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        4 => {
            for px in pixels.chunks_exact(2) {
                rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
        }
        3 => {
            if palette.is_empty() {
                return Err(PngError::MissingPalette);
            }
            for (i, &idx) in pixels.iter().enumerate() {
                let rgb = palette.get(idx as usize).copied().unwrap_or([0, 0, 0]);
                let a = trns.get(idx as usize).copied().unwrap_or(255);
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
            }
        }
        _ => unreachable!(),
    }

    Ok(PngImage {
        width,
        height,
        rgba,
    })
}

/// RGBA görüntüyü `size × size` boyutuna en yakın komşu ile ölçekler.
pub fn resample_nearest(img: &PngImage, size: u32) -> PngImage {
    if img.width == size && img.height == size {
        return img.clone();
    }
    let mut out = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        let sy = (y as u64 * img.height as u64) / size as u64;
        for x in 0..size {
            let sx = (x as u64 * img.width as u64) / size as u64;
            let si = ((sy * img.width as u64 + sx) * 4) as usize;
            let di = ((y * size + x) * 4) as usize;
            out[di..di + 4].copy_from_slice(&img.rgba[si..si + 4]);
        }
    }
    PngImage {
        width: size,
        height: size,
        rgba: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftya_protocol::deflate::zlib_compress;

    fn chunk(typ: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(typ);
        out.extend_from_slice(data);
        out.extend_from_slice(&[0, 0, 0, 0]); // CRC (doğrulanmıyor)
        out
    }

    /// Test için RGBA PNG üret (filtre 0).
    fn build_rgba_png(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
        let mut raw = Vec::new();
        for y in 0..height {
            raw.push(0); // filtre: none
            let row = &pixels[(y as usize * width as usize * 4)..((y as usize + 1) * width as usize * 4)];
            raw.extend_from_slice(row);
        }
        let mut png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // depth8, rgba
        png.extend(chunk(b"IHDR", &ihdr));
        png.extend(chunk(b"IDAT", &zlib_compress(&raw)));
        png.extend(chunk(b"IEND", &[]));
        png
    }

    #[test]
    fn decodes_rgba_pixels() {
        // 2×2: kırmızı, yeşil / mavi, beyaz
        let pixels = [
            255, 0, 0, 255, 0, 255, 0, 255, // satır 0
            0, 0, 255, 255, 255, 255, 255, 128, // satır 1
        ];
        let png = build_rgba_png(2, 2, &pixels);
        let img = decode_png(&png).unwrap();
        assert_eq!(img.width, 2);
        assert_eq!(img.height, 2);
        assert_eq!(img.rgba, pixels);
    }

    #[test]
    fn rgb_expands_to_rgba() {
        let mut raw = Vec::new();
        let row = [10u8, 20, 30, 40, 50, 60]; // 2 piksel RGB
        raw.push(0);
        raw.extend_from_slice(&row);
        let mut png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        png.extend(chunk(b"IHDR", &ihdr));
        png.extend(chunk(b"IDAT", &zlib_compress(&raw)));
        png.extend(chunk(b"IEND", &[]));
        let img = decode_png(&png).unwrap();
        assert_eq!(img.rgba, [10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn sub_filter_reconstruction() {
        // Filtre 1 (Sub): ikinci bayt = ham - önceki
        let mut raw = Vec::new();
        raw.push(1); // sub
        raw.extend_from_slice(&[100u8, 50]); // 100, 100+50=150
        let mut png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&1u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 0, 0, 0, 0]); // gri
        png.extend(chunk(b"IHDR", &ihdr));
        png.extend(chunk(b"IDAT", &zlib_compress(&raw)));
        png.extend(chunk(b"IEND", &[]));
        let img = decode_png(&png).unwrap();
        assert_eq!(img.rgba, [100, 100, 100, 255, 150, 150, 150, 255]);
    }

    #[test]
    fn not_png_rejected() {
        assert_eq!(decode_png(b"hello world").unwrap_err(), PngError::NotPng);
    }

    #[test]
    fn truncated_rejected() {
        let png = build_rgba_png(2, 2, &[0u8; 16]);
        assert!(decode_png(&png[..20]).is_err());
    }

    /// Gerçek texture dosyası: assets/block/stone.png (32×32 RGBA).
    #[test]
    fn decodes_real_asset_png() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/block/stone.png"
        );
        let bytes = std::fs::read(path).expect("assets/block/stone.png okunmalı");
        let img = decode_png(&bytes).expect("gerçek PNG çözülmeli");
        assert_eq!(img.width, 32);
        assert_eq!(img.height, 32);
        assert_eq!(img.rgba.len(), 32 * 32 * 4);
        // Gerçek doku: her piksel aynı değil
        let first = &img.rgba[0..4];
        let mut differs = 0;
        for px in img.rgba.chunks_exact(4) {
            if px != first {
                differs += 1;
            }
        }
        assert!(differs > 10, "doku verisi gerçek görünmeli");
    }

    #[test]
    fn resample_upscales() {
        let img = PngImage {
            width: 16,
            height: 16,
            rgba: vec![7u8; 16 * 16 * 4],
        };
        let out = resample_nearest(&img, 32);
        assert_eq!((out.width, out.height), (32, 32));
        assert_eq!(out.rgba.len(), 32 * 32 * 4);
        assert!(out.rgba.iter().all(|&b| b == 7));
    }
}
