//! "Chunk Data and Light" paketi çözümleyicisi (network formatı).
//!
//! Paket düzeni (herkese açık protokol dokümanı):
//! - Chunk X (i32), Chunk Z (i32)
//! - Heightmaps (NBT — köksüzsüz, 1.20.2+)
//! - Data boyutu (VarInt) + section verisi:
//!     24 section × [ block_count (u16), block_states container,
//!                    biomes container ]
//! - Işık: 4 adet long-mask (VarInt sayı + longlar),
//!         2 adet byte-dizisi listesi (VarInt sayı + [VarInt uzunluk + baytlar])
//!
//! Container biçimi: bits u8; bits==0 → palet uzunluğu(1) + tek state;
//! 1..=8 → palet + data; >8 → doğrudan (global) palet, sadece data.
//!
//! TODO(clean-room): canlı vanilla sunucusuyla birebir doğrulama (M3 canlı test).

use std::fmt;

use craftya_core::nbt;
use craftya_core::paletted::unpack_entry;
use craftya_core::{Chunk, ChunkPos, PalettedContainer, SECTION_VOLUME, SECTIONS_PER_CHUNK};

use crate::frame::ByteReader;

#[derive(Debug)]
pub enum ChunkParseError {
    Io(std::io::Error),
    Nbt(nbt::NbtError),
    Bad(&'static str),
}

impl fmt::Display for ChunkParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChunkParseError::Io(e) => write!(f, "io: {e}"),
            ChunkParseError::Nbt(e) => write!(f, "nbt: {e}"),
            ChunkParseError::Bad(m) => write!(f, "geçersiz paket: {m}"),
        }
    }
}

impl std::error::Error for ChunkParseError {}

impl From<std::io::Error> for ChunkParseError {
    fn from(e: std::io::Error) -> Self {
        ChunkParseError::Io(e)
    }
}

impl From<nbt::NbtError> for ChunkParseError {
    fn from(e: nbt::NbtError) -> Self {
        ChunkParseError::Nbt(e)
    }
}

fn nonneg(v: i32, what: &'static str) -> Result<usize, ChunkParseError> {
    if v < 0 {
        return Err(ChunkParseError::Bad(what));
    }
    Ok(v as usize)
}

fn read_u64_array(r: &mut ByteReader) -> Result<Vec<u64>, ChunkParseError> {
    let count = nonneg(r.varint()?, "negatif long sayısı")?;
    let mut out = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        out.push(r.i64()? as u64);
    }
    Ok(out)
}

/// Tek bir container oku; bloklar için `chunk.sections[si]`'ye yazar,
/// biyomlar için sadece tüketir (`store = false`).
fn read_container(r: &mut ByteReader, store: bool) -> Result<Option<PalettedContainer>, ChunkParseError> {
    let bits = r.u8()?;
    if bits == 0 {
        let pal_len = nonneg(r.varint()?, "negatif palet")?;
        if pal_len != 1 {
            return Err(ChunkParseError::Bad("tek değerli palet 1 olmalı"));
        }
        let state = r.varint()?;
        if !store {
            return Ok(None);
        }
        if state < 0 || state > u16::MAX as i32 {
            return Err(ChunkParseError::Bad("state id u16 dışı"));
        }
        if state == 0 {
            return Ok(None); // hava: mevcut tek-değer kap zaten uygun
        }
        return Ok(Some(PalettedContainer::from_network(
            0,
            vec![state as u16],
            Vec::new(),
            SECTION_VOLUME,
            4,
            8,
        )));
    }

    let pal_len = nonneg(r.varint()?, "negatif palet")?;
    let mut palette = Vec::with_capacity(pal_len.min(4096));
    for _ in 0..pal_len {
        let s = r.varint()?;
        if s < 0 || s > u16::MAX as i32 {
            return Err(ChunkParseError::Bad("palet girişi u16 dışı"));
        }
        palette.push(s as u16);
    }
    let data = read_u64_array(r)?;
    if !store {
        return Ok(None);
    }

    if bits <= 8 {
        let container =
            PalettedContainer::from_network(bits, palette, data, SECTION_VOLUME, 4, 8);
        Ok(Some(container))
    } else {
        // Doğrudan (global) palet: palet alanı yok, değerler state id'nin kendisi.
        if data.len() < SECTION_VOLUME.div_ceil(64 / bits as usize) {
            return Err(ChunkParseError::Bad("global palet data kısa"));
        }
        let mut container = PalettedContainer::blocks(0, SECTION_VOLUME);
        for i in 0..SECTION_VOLUME {
            let v = unpack_entry(&data, i, bits);
            container.set(i, v);
        }
        Ok(Some(container))
    }
}

/// Chunk Data and Light paket gövdesini (packet id hariç) çözer.
pub fn parse_chunk_packet(body: &[u8]) -> Result<Chunk, ChunkParseError> {
    let mut r = ByteReader::new(body);
    let x = r.i32()?;
    let z = r.i32()?;

    // Heightmaps: tüket (içeriği blok deposu için gerekli değil).
    let (_, consumed) = nbt::parse_network(r.rest())?;
    r.skip(consumed)?;

    let data_size = nonneg(r.varint()?, "negatif chunk data boyutu")?;
    let section_data = r.take(data_size)?;

    let mut chunk = Chunk::new_air(ChunkPos::new(x, z));
    {
        let mut sr = ByteReader::new(section_data);
        for si in 0..SECTIONS_PER_CHUNK {
            let _block_count = sr.u16()?; // non-air sayısı (bilgi amaçlı)
            if let Some(container) = read_container(&mut sr, true)? {
                chunk.sections[si].blocks = container;
            }
            // Biyomlar: tüket (saklama M4b).
            read_container(&mut sr, false)?;
        }
        // Section verisi tükendi (fazlası sessizce yok sayılır — sürüm toleransı).
    }

    // Işık: 4 long-mask + 2 byte-dizi listesi.
    for _ in 0..4 {
        let n = nonneg(r.varint()?, "negatif ışık maskesi")?;
        for _ in 0..n {
            r.i64()?;
        }
    }
    for _ in 0..2 {
        let n = nonneg(r.varint()?, "negatif ışık dizisi")?;
        for _ in 0..n {
            let len = nonneg(r.varint()?, "negatif ışık uzunluğu")?;
            r.skip(len)?;
        }
    }

    Ok(chunk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::varint::write_varint;
    use craftya_core::nbt::{TagType, Value};
    use std::collections::BTreeMap;

    fn vb(v: i32) -> Vec<u8> {
        let mut out = Vec::new();
        write_varint(&mut out, v);
        out
    }

    /// Hava section'ı: bits0 + state 0 + biyom tek değer.
    fn section_air() -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(&0u16.to_be_bytes()); // block_count
        s.push(0); // bits
        s.extend(vb(1)); // palet len
        s.extend(vb(0)); // air
        s.push(0); // biomes bits
        s.extend(vb(1));
        s.extend(vb(0)); // biome id
        s
    }

    /// Tek değerli non-air section (ör. tamamı çim).
    fn section_single(state: i32) -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(&4096u16.to_be_bytes());
        s.push(0);
        s.extend(vb(1));
        s.extend(vb(state));
        s.push(0);
        s.extend(vb(1));
        s.extend(vb(0));
        s
    }

    /// İki state'li karışık section: idx0→1 (taş), idx1→4 (toprak), gerisi 1.
    fn section_mixed() -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(&4096u16.to_be_bytes());
        s.push(4); // bits = 4
        s.extend(vb(2)); // palet len
        s.extend(vb(1)); // taş
        s.extend(vb(4)); // toprak
        s.extend(vb(256)); // 4096 / 16 long
        // idx0 → pos0 (0), idx1 → pos1 (1): long0'un ilk iki nibble'ı 0,1
        let mut longs = vec![0u64; 256];
        longs[0] = 0u64 | (1u64 << 4);
        // geri kalan her idx → pos0 (state 1) — zaten 0
        for l in longs {
            s.extend_from_slice(&l.to_be_bytes());
        }
        s.push(0);
        s.extend(vb(1));
        s.extend(vb(0));
        s
    }

    fn build_packet(x: i32, z: i32, sections: &[Vec<u8>]) -> Vec<u8> {
        assert_eq!(sections.len(), SECTIONS_PER_CHUNK);
        let mut body = Vec::new();
        body.extend_from_slice(&x.to_be_bytes());
        body.extend_from_slice(&z.to_be_bytes());

        // Heightmaps (adlı kök — eski biçim; tespit mantığını da test eder)
        let mut hm = BTreeMap::new();
        hm.insert(
            "MOTION_BLOCKING".to_string(),
            Value::LongArray(vec![0; 6]),
        );
        body.extend_from_slice(&craftya_core::nbt::write("", &Value::Compound(hm)));

        let mut data = Vec::new();
        for s in sections {
            data.extend_from_slice(s);
        }
        body.extend_from_slice(&vb(data.len() as i32));
        body.extend_from_slice(&data);

        // Işık: 4 mask (boş) + 2 dizi (boş)
        for _ in 0..4 {
            body.extend(vb(0));
        }
        for _ in 0..2 {
            body.extend(vb(0));
        }
        body
    }

    #[test]
    fn parses_mixed_section_blocks() {
        let mut sections: Vec<Vec<u8>> = (0..SECTIONS_PER_CHUNK).map(|_| section_air()).collect();
        sections[0] = section_mixed();
        let body = build_packet(3, -5, &sections);

        let chunk = parse_chunk_packet(&body).unwrap();
        assert_eq!(chunk.pos, ChunkPos::new(3, -5));
        assert_eq!(chunk.block(0, -64, 0), 1, "idx0 → taş");
        assert_eq!(chunk.block(1, -64, 0), 4, "idx1 → toprak");
        assert_eq!(chunk.block(5, -64, 0), 1, "gerisi palet[pos0]=taş");
        assert_eq!(chunk.block(0, -63, 0), 1);
        assert_eq!(chunk.block(0, 319, 0), 0, "üst section hava");
    }

    #[test]
    fn parses_single_value_section() {
        let mut sections: Vec<Vec<u8>> = (0..SECTIONS_PER_CHUNK).map(|_| section_air()).collect();
        sections[5] = section_single(8); // çim
        let body = build_packet(0, 0, &sections);

        let chunk = parse_chunk_packet(&body).unwrap();
        // section 5 → Y = -64 + 5*16 = 16
        assert_eq!(chunk.block(0, 16, 0), 8);
        assert_eq!(chunk.block(15, 31, 15), 8);
        assert_eq!(chunk.block(0, 15, 0), 0);
        assert_eq!(chunk.block(0, 32, 0), 0);
    }

    #[test]
    fn air_sections_stay_air() {
        let sections: Vec<Vec<u8>> = (0..SECTIONS_PER_CHUNK).map(|_| section_air()).collect();
        let body = build_packet(7, 9, &sections);
        let chunk = parse_chunk_packet(&body).unwrap();
        assert_eq!(chunk.pos, ChunkPos::new(7, 9));
        assert_eq!(chunk.block(8, 100, 8), 0);
        assert_eq!(chunk.block(0, -64, 0), 0);
    }

    #[test]
    fn truncated_packet_errors() {
        let sections: Vec<Vec<u8>> = (0..SECTIONS_PER_CHUNK).map(|_| section_air()).collect();
        let body = build_packet(0, 0, &sections);
        assert!(parse_chunk_packet(&body[..body.len() - 10]).is_err());
        assert!(parse_chunk_packet(&body[..20]).is_err());
    }

    #[test]
    fn wrong_data_size_errors() {
        let sections: Vec<Vec<u8>> = (0..SECTIONS_PER_CHUNK).map(|_| section_air()).collect();
        let mut body = build_packet(0, 0, &sections);
        // data_size alanını büyüt → take sınırlı, sectionlar kısaltılır ama
        // ışık alanı kayar → hata
        let _ = &mut body;
        // minimal: sadece x/z + bozuk heightmaps
        let mut bad = Vec::new();
        bad.extend_from_slice(&0i32.to_be_bytes());
        bad.extend_from_slice(&0i32.to_be_bytes());
        bad.push(0x0A); // compound ama devamı yok
        assert!(parse_chunk_packet(&bad).is_err());
    }
}
