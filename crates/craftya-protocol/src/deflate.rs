//! DEFLATE (RFC 1951) + zlib (RFC 1950) — sıfırdan implementasyon.
//!
//! Protokolde sunucu sıkıştırma (Set Compression) ve PNG dosyaları için
//! gerekli. Herkese açık RFC'ye göre yazıldı (clean-room).
//!
//! - `inflate`: ham DEFLATE çözücü (stored + fixed + dynamic Huffman)
//! - `zlib_decompress`: zlib sarmalayıcı + Adler-32 doğrulama
//! - `zlib_compress`: geçerli zlib çıktısı (stored bloklar — sıkıştırma
//!   oranı düşük ama protokolce geçerli; M5'te gerekirse fixed-Huffman eklenir)

use std::fmt;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DeflateError {
    UnexpectedEof,
    InvalidBlockType(u8),
    Oversubscribed,
    IncompleteCode,
    InvalidCodeLength,
    InvalidLengthCode(u16),
    InvalidDistanceCode(u16),
    DistanceTooFar(usize),
    BadZlibHeader,
    AdlerMismatch { expected: u32, actual: u32 },
}

impl fmt::Display for DeflateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeflateError::UnexpectedEof => write!(f, "beklenmeyen deflate sonu"),
            DeflateError::InvalidBlockType(t) => write!(f, "geçersiz blok türü {t}"),
            DeflateError::Oversubscribed => write!(f, "huffman kodu taştı"),
            DeflateError::IncompleteCode => write!(f, "eksik huffman kodu"),
            DeflateError::InvalidCodeLength => write!(f, "geçersiz kod uzunluğu"),
            DeflateError::InvalidLengthCode(s) => write!(f, "geçersiz uzunluk sembolü {s}"),
            DeflateError::InvalidDistanceCode(s) => write!(f, "geçersiz mesafe sembolü {s}"),
            DeflateError::DistanceTooFar(d) => write!(f, "mesafe çok uzak: {d}"),
            DeflateError::BadZlibHeader => write!(f, "geçersiz zlib başlığı"),
            DeflateError::AdlerMismatch { expected, actual } => {
                write!(f, "adler32 uyuşmadı: beklenen {expected:#x}, gelen {actual:#x}")
            }
        }
    }
}

impl std::error::Error for DeflateError {}

/// LSB-first bit okuyucu.
struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn bit(&mut self) -> Result<u8, DeflateError> {
        let byte = *self
            .data
            .get(self.bit_pos >> 3)
            .ok_or(DeflateError::UnexpectedEof)?;
        let b = (byte >> (self.bit_pos & 7)) & 1;
        self.bit_pos += 1;
        Ok(b)
    }

    /// n bit (0..=32), ilk okunan bit en düşüktür.
    fn bits(&mut self, n: u8) -> Result<u32, DeflateError> {
        let mut v = 0u32;
        for i in 0..n {
            v |= (self.bit()? as u32) << i;
        }
        Ok(v)
    }

    fn align_byte(&mut self) {
        self.bit_pos = (self.bit_pos + 7) & !7;
    }

    fn byte(&mut self) -> Result<u8, DeflateError> {
        let b = *self
            .data
            .get(self.bit_pos >> 3)
            .ok_or(DeflateError::UnexpectedEof)?;
        self.bit_pos += 8;
        Ok(b)
    }

    fn u16_le(&mut self) -> Result<u16, DeflateError> {
        let lo = self.byte()? as u16;
        let hi = self.byte()? as u16;
        Ok(lo | (hi << 8))
    }

    /// Bit konumundan türetilen tüketilen bayt sayısı (yuvarlanmış).
    fn consumed_bytes(&self) -> usize {
        self.bit_pos.div_ceil(8)
    }
}

/// Kanonik huffman tablosu (puff tarzı çözümleme).
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn construct(lengths: &[u16]) -> Result<Huffman, DeflateError> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l as usize >= 16 {
                return Err(DeflateError::InvalidCodeLength);
            }
            counts[l as usize] += 1;
        }
        counts[0] = 0; // kullanılmayan semboller

        // Taşma kontrolü
        let mut left = 1i32;
        for len in 1..16 {
            left <<= 1;
            left -= counts[len] as i32;
            if left < 0 {
                return Err(DeflateError::Oversubscribed);
            }
        }

        let mut offsets = [0u16; 16];
        for len in 1..15 {
            offsets[len + 1] = offsets[len] + counts[len];
        }
        let mut symbols = vec![0u16; counts[1..].iter().sum::<u16>() as usize];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                let idx = offsets[l as usize] as usize;
                if idx >= symbols.len() {
                    return Err(DeflateError::IncompleteCode);
                }
                symbols[idx] = sym as u16;
                offsets[l as usize] += 1;
            }
        }
        Ok(Huffman { counts, symbols })
    }

    fn decode(&self, br: &mut BitReader) -> Result<u16, DeflateError> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..16 {
            code |= br.bit()? as i32;
            let count = self.counts[len] as i32;
            if code - first < count {
                let idx = (index + (code - first)) as usize;
                let sym = *self
                    .symbols
                    .get(idx)
                    .ok_or(DeflateError::IncompleteCode)?;
                return Ok(sym);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(DeflateError::IncompleteCode)
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
    13, 13,
];

fn fixed_lit_lengths() -> [u16; 288] {
    let mut l = [0u16; 288];
    for (i, v) in l.iter_mut().enumerate() {
        *v = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    l
}

fn fixed_dist_lengths() -> [u16; 32] {
    [5u16; 32]
}

fn inflate_block(
    br: &mut BitReader,
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
) -> Result<(), DeflateError> {
    loop {
        let sym = lit.decode(br)?;
        if sym < 256 {
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(()); // blok sonu
        } else {
            let li = sym as usize - 257;
            if li >= LENGTH_BASE.len() {
                return Err(DeflateError::InvalidLengthCode(sym));
            }
            let len = LENGTH_BASE[li] as usize + br.bits(LENGTH_EXTRA[li])? as usize;
            let dsym = dist.decode(br)? as usize;
            if dsym >= DIST_BASE.len() {
                return Err(DeflateError::InvalidDistanceCode(dsym as u16));
            }
            let d = DIST_BASE[dsym] as usize + br.bits(DIST_EXTRA[dsym])? as usize;
            if d > out.len() {
                return Err(DeflateError::DistanceTooFar(d));
            }
            let start = out.len() - d;
            // Bayt bayt kopyala → örtüşen kopyalar (RLE) doğru çalışır.
            for i in 0..len {
                let b = out[start + i];
                out.push(b);
            }
        }
    }
}

fn read_dynamic_tables(
    br: &mut BitReader,
) -> Result<(Huffman, Huffman), DeflateError> {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    let hclen = br.bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(DeflateError::InvalidCodeLength);
    }

    let mut cl_lengths = [0u16; 19];
    for i in 0..hclen {
        cl_lengths[ORDER[i]] = br.bits(3)? as u16;
    }
    let cl = Huffman::construct(&cl_lengths)?;

    let mut lengths = vec![0u16; hlit + hdist];
    let mut i = 0;
    while i < lengths.len() {
        let sym = cl.decode(br)?;
        match sym {
            0..=15 => {
                lengths[i] = sym;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err(DeflateError::InvalidCodeLength);
                }
                let prev = lengths[i - 1];
                let rep = 3 + br.bits(2)? as usize;
                for _ in 0..rep {
                    if i >= lengths.len() {
                        return Err(DeflateError::InvalidCodeLength);
                    }
                    lengths[i] = prev;
                    i += 1;
                }
            }
            17 => {
                let rep = 3 + br.bits(3)? as usize;
                i += rep;
                if i > lengths.len() {
                    return Err(DeflateError::InvalidCodeLength);
                }
            }
            18 => {
                let rep = 11 + br.bits(7)? as usize;
                i += rep;
                if i > lengths.len() {
                    return Err(DeflateError::InvalidCodeLength);
                }
            }
            _ => return Err(DeflateError::InvalidCodeLength),
        }
    }
    if lengths.get(256).copied().unwrap_or(0) == 0 {
        return Err(DeflateError::InvalidCodeLength); // blok sonu sembolü yok
    }
    let lit = Huffman::construct(&lengths[..hlit])?;
    let dist = Huffman::construct(&lengths[hlit..])?;
    Ok((lit, dist))
}

/// Ham DEFLATE çöz. Bit konumunu da döndürür (zlib trailer'ı için).
pub fn inflate_ex(data: &[u8]) -> Result<(Vec<u8>, usize), DeflateError> {
    let mut br = BitReader::new(data);
    let mut out = Vec::with_capacity(data.len() * 4);
    loop {
        let last = br.bits(1)?;
        let btype = br.bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                let len = br.u16_le()?;
                let nlen = br.u16_le()?;
                if len != !nlen {
                    return Err(DeflateError::InvalidBlockType(0));
                }
                for _ in 0..len {
                    out.push(br.byte()?);
                }
            }
            1 => {
                let lit = Huffman::construct(&fixed_lit_lengths())?;
                let dist = Huffman::construct(&fixed_dist_lengths())?;
                inflate_block(&mut br, &lit, &dist, &mut out)?;
            }
            2 => {
                let (lit, dist) = read_dynamic_tables(&mut br)?;
                inflate_block(&mut br, &lit, &dist, &mut out)?;
            }
            _ => return Err(DeflateError::InvalidBlockType(btype as u8)),
        }
        if last == 1 {
            break;
        }
    }
    let consumed = br.consumed_bytes();
    Ok((out, consumed))
}

/// Ham DEFLATE çöz (sarmalayıcı yok).
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, DeflateError> {
    inflate_ex(data).map(|(v, _)| v)
}

/// Adler-32 (RFC 1950).
pub fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// zlib sarmalayıcısını çöz + Adler-32 doğrula.
pub fn zlib_decompress(data: &[u8]) -> Result<Vec<u8>, DeflateError> {
    if data.len() < 6 {
        return Err(DeflateError::BadZlibHeader);
    }
    let cmf = data[0];
    let flg = data[1];
    if cmf & 0x0F != 8 {
        return Err(DeflateError::BadZlibHeader); // CM != 8 (deflate)
    }
    if ((cmf as u16) << 8 | flg as u16) % 31 != 0 {
        return Err(DeflateError::BadZlibHeader);
    }
    if flg & 0x20 != 0 {
        return Err(DeflateError::BadZlibHeader); // FDICT desteklenmiyor
    }
    let (out, consumed) = inflate_ex(&data[2..])?;
    let trailer_at = 2 + consumed;
    if data.len() < trailer_at + 4 {
        return Err(DeflateError::UnexpectedEof);
    }
    let expected = u32::from_be_bytes([
        data[trailer_at],
        data[trailer_at + 1],
        data[trailer_at + 2],
        data[trailer_at + 3],
    ]);
    let actual = adler32(&out);
    if expected != actual {
        return Err(DeflateError::AdlerMismatch { expected, actual });
    }
    Ok(out)
}

/// Geçerli zlib çıktısı üret (stored bloklar — düşük oran, tam geçerlilik).
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    out.extend_from_slice(&[0x78, 0x01]); // CMF/FLG: deflate, FLEVEL=0
    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    } else {
        let mut i = 0;
        while i < data.len() {
            let chunk = (data.len() - i).min(65535);
            let last = i + chunk == data.len();
            out.push(if last { 0x01 } else { 0x00 }); // byte-hizalı stored blok
            out.extend_from_slice(&(chunk as u16).to_le_bytes());
            out.extend_from_slice(&(!(chunk as u16)).to_le_bytes());
            out.extend_from_slice(&data[i..i + chunk]);
            i += chunk;
        }
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Python `zlib.compress` ile üretildi (cross-check vektörleri).
    #[test]
    fn python_zlib_vectors_decompress() {
        // kisa = b'merhaba craftya' → fixed huffman
        let v = hex("789ccb4d2dca484c4a54482e4a4c2ba94c04002e9705db");
        assert_eq!(zlib_decompress(&v).unwrap(), b"merhaba craftya");

        // tekrar = b'abcabc...' ×40 → 120 bayt
        let v = hex("789c4b4c4a4e1c080400dbf62df1");
        let expect: Vec<u8> = b"abcabcabcabcabcabcabcabcabcabc".iter().copied().cycle().take(120).collect();
        assert_eq!(zlib_decompress(&v).unwrap(), expect);

        // bosluk = bytes(range(256))*3 → DYNAMIC huffman
        // (python: b = bytes(range(256)); b*3 → dizi 3 kez tekrar)
        let v = hex("789c6360646266616563e7e0e4e2e6e1e5e3171014121611151397909492969195935750545256515553d7d0d4d2d6d1d5d33730343236313533b7b0b4b2b6b1b5b37770747276717573f7f0f4f2f6f1f5f30f080c0a0e090d0b8f888c8a8e898d8b4f484c4a4e494d4bcfc8cccacec9cdcb2f282c2a2e292d2bafa8acaaaea9adab6f686c6a6e696d6befe8eceaeee9edeb9f3071d2e42953a74d9f3173d6ec3973e7cd5fb070d1e2254b972d5fb172d5ea356bd7addfb071d3e62d5bb76ddfb173d7ee3d7bf7ed3f70f0d0e123478f1d3f71f2d4e93367cf9dbf70f1d2e52b57af5dbf71f3d6ed3b77efdd7ff0f0d1e3274f9f3d7ff1f2d5eb376fdfbdfff0f1d3e72f5fbf7dfff1f3d7ef3f7ffffd6718f5ff88f63f00a0627e90");
        let unit: Vec<u8> = (0..=255u8).collect();
        let expect: Vec<u8> = unit
            .iter()
            .copied()
            .cycle()
            .take(768)
            .collect();
        let out = zlib_decompress(&v).unwrap();
        assert_eq!(out.len(), 768);
        assert_eq!(out, expect, "dynamic huffman çözümlü olmalı");
    }

    #[test]
    fn compress_decompress_roundtrip() {
        let samples: Vec<Vec<u8>> = vec![
            b"".to_vec(),
            b"a".to_vec(),
            b"merhaba craftya".to_vec(),
            (0..=255u8).collect::<Vec<_>>(),
            vec![7u8; 100_000], // 65535+ → iki stored blok
            b"abc".repeat(50_000),
        ];
        for data in samples {
            let c = zlib_compress(&data);
            let back = zlib_decompress(&c).unwrap();
            assert_eq!(back, data, "roundtrip len={}", data.len());
        }
    }

    #[test]
    fn compress_header_is_valid_zlib() {
        let c = zlib_compress(b"test");
        assert_eq!(c[0], 0x78);
        let cmf = c[0] as u16;
        let flg = c[1] as u16;
        assert_eq!((cmf << 8 | flg) % 31, 0);
        assert_eq!(c[0] & 0x0F, 8); // CM = deflate
    }

    #[test]
    fn adler32_known_values() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"a"), 0x00620062);
        // python: zlib.adler32(b'merhaba craftya') = 0x2e9705db
        assert_eq!(adler32(b"merhaba craftya"), 0x2e97_05db);
    }

    #[test]
    fn bad_header_rejected() {
        assert!(zlib_decompress(b"\x00\x00\x00\x00\x00\x00").is_err());
        assert!(zlib_decompress(b"xx").is_err());
    }

    #[test]
    fn corrupt_adler_rejected() {
        let mut c = zlib_compress(b"veri veri veri");
        let n = c.len();
        c[n - 1] ^= 0xFF;
        assert!(matches!(
            zlib_decompress(&c),
            Err(DeflateError::AdlerMismatch { .. })
        ));
    }

    #[test]
    fn truncated_stream_errors() {
        let c = zlib_compress(b"uzun bir veri olsun bu");
        assert!(zlib_decompress(&c[..c.len() - 6]).is_err());
    }

    #[test]
    fn raw_inflate_works() {
        // zlib_compress çıktısından başlığı ve trailer'ı çıkar → ham inflate
        let data = b"selam dunya, inflate testi";
        let c = zlib_compress(data);
        let raw = &c[2..c.len() - 4];
        assert_eq!(inflate(raw).unwrap(), data);
    }
}
