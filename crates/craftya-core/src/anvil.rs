//! Chunk ↔ Anvil NBT serileştirme (modern 1.18+ chunk formatı).
//!
//! Herkese açık chunk formatı bilgisine göre sıfırdan yazıldı (clean-room).
//! Format özeti:
//! - Kök: xPos/zPos (int), yPos (byte, min section Y = -4), Status (string),
//!   DataVersion (int), sections (list of compound)
//! - Section: Y (byte), block_states { palette: [ {Name} ], data?: long[] },
//!   biomes { palette: [string] } (tek değerli, data'sız)
//! - data yoksa tek değerli palet; bits = max(4, ceil(log2(palet)))
//!
//! Sınırlılıklar (M3/M4'te genişleyecek):
//! - `Properties` yok: yalnızca default state'ler (registry'deki kayıtlar).
//! - Biyomlar tek değerli "minecraft:plains" (M4 paritesi).
//! - `data` uzunluğu doğrulanmadan kabul edilmez (güvenli giriş).

use std::collections::BTreeMap;
use std::fmt;

use crate::block::{BlockRegistry, BlockStateId};
use crate::chunk::{Chunk, ChunkPos, MIN_Y, SECTIONS_PER_CHUNK, SECTION_VOLUME};
use crate::nbt::{TagType, Value};
use crate::paletted::PalettedContainer;

/// Bölüm durumu: tam üretilmiş chunk.
pub const STATUS_FULL: &str = "minecraft:full";
/// Varsayılan biyom (geçici — M4'te parite gelecek).
pub const DEFAULT_BIOME: &str = "minecraft:plains";

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AnvilError {
    MissingField(&'static str),
    UnknownBlock(String),
    BadFormat(&'static str),
}

impl fmt::Display for AnvilError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnvilError::MissingField(k) => write!(f, "alan eksik: {k}"),
            AnvilError::UnknownBlock(n) => write!(f, "bilinmeyen blok: {n}"),
            AnvilError::BadFormat(m) => write!(f, "geçersiz format: {m}"),
        }
    }
}

impl std::error::Error for AnvilError {}

/// Chunk → anvil kök NBT (`Value::Compound`).
pub fn chunk_to_nbt(
    chunk: &Chunk,
    reg: &BlockRegistry,
    data_version: i32,
) -> Result<Value, AnvilError> {
    let mut sections = Vec::with_capacity(SECTIONS_PER_CHUNK);
    for (i, sec) in chunk.sections.iter().enumerate() {
        let y = (MIN_Y / 16 + i as i32) as i8;

        let (palette_states, data) = sec.blocks.to_palette_data();
        let mut pal_items = Vec::with_capacity(palette_states.len());
        for &s in &palette_states {
            let name = reg
                .name_of_state(BlockStateId(s))
                .ok_or_else(|| AnvilError::UnknownBlock(format!("state {s}")))?;
            let mut entry = BTreeMap::new();
            entry.insert("Name".to_string(), Value::String(name.to_string()));
            pal_items.push(Value::Compound(entry));
        }

        let mut block_states = BTreeMap::new();
        block_states.insert(
            "palette".to_string(),
            Value::List(TagType::Compound, pal_items),
        );
        if let Some(d) = data {
            // NBT LongArray i64 ister; paletted katman u64 kullanır.
            block_states.insert(
                "data".to_string(),
                Value::LongArray(d.into_iter().map(|v| v as i64).collect()),
            );
        }

        let mut biomes = BTreeMap::new();
        biomes.insert(
            "palette".to_string(),
            Value::List(
                TagType::String,
                vec![Value::String(DEFAULT_BIOME.to_string())],
            ),
        );

        let mut sec_map = BTreeMap::new();
        sec_map.insert("Y".to_string(), Value::Byte(y));
        sec_map.insert("block_states".to_string(), Value::Compound(block_states));
        sec_map.insert("biomes".to_string(), Value::Compound(biomes));
        sections.push(Value::Compound(sec_map));
    }

    let mut root = BTreeMap::new();
    root.insert("xPos".to_string(), Value::Int(chunk.pos.0));
    root.insert("zPos".to_string(), Value::Int(chunk.pos.1));
    root.insert("yPos".to_string(), Value::Byte((MIN_Y / 16) as i8));
    root.insert("Status".to_string(), Value::String(STATUS_FULL.to_string()));
    root.insert("LastUpdate".to_string(), Value::Long(0));
    root.insert("InhabitedTime".to_string(), Value::Long(0));
    root.insert("DataVersion".to_string(), Value::Int(data_version));
    root.insert("sections".to_string(), Value::List(TagType::Compound, sections));
    Ok(Value::Compound(root))
}

fn ceil_log2(len: usize) -> u8 {
    debug_assert!(len > 1);
    (usize::BITS - (len - 1).leading_zeros()) as u8
}

/// Anvil kök NBT → Chunk. Registry'de olmayan blok adı hata verir.
pub fn chunk_from_nbt(root: &Value, reg: &BlockRegistry) -> Result<Chunk, AnvilError> {
    let x = root
        .get("xPos")
        .and_then(Value::as_i32)
        .ok_or(AnvilError::MissingField("xPos"))?;
    let z = root
        .get("zPos")
        .and_then(Value::as_i32)
        .ok_or(AnvilError::MissingField("zPos"))?;
    let mut chunk = Chunk::new_air(ChunkPos::new(x, z));

    let sections = root
        .get("sections")
        .and_then(Value::as_list)
        .ok_or(AnvilError::MissingField("sections"))?;

    for sec in sections {
        let y = sec
            .get("Y")
            .and_then(Value::as_i32)
            .ok_or(AnvilError::MissingField("Y"))?;
        let idx = (y - MIN_Y / 16) as usize;
        if idx >= SECTIONS_PER_CHUNK {
            return Err(AnvilError::BadFormat("Y aralık dışı"));
        }

        let block_states = sec
            .get("block_states")
            .ok_or(AnvilError::MissingField("block_states"))?;
        let pal = block_states
            .get("palette")
            .and_then(Value::as_list)
            .ok_or(AnvilError::MissingField("palette"))?;
        if pal.is_empty() {
            return Err(AnvilError::BadFormat("boş palet"));
        }

        let mut ids = Vec::with_capacity(pal.len());
        for entry in pal {
            let name = entry
                .get("Name")
                .and_then(Value::as_str)
                .ok_or(AnvilError::MissingField("Name"))?;
            let def = reg
                .by_name(name)
                .ok_or_else(|| AnvilError::UnknownBlock(name.to_string()))?;
            ids.push(def.default_state.0);
        }

        if ids.len() == 1 {
            // Tek değerli bölüm: hava ise dokunma, değilse tek-değer kap kur.
            if ids[0] != 0 {
                chunk.sections[idx].blocks =
                    PalettedContainer::from_network(0, ids, Vec::new(), SECTION_VOLUME, 4, 8);
            }
        } else {
            let bits = ceil_log2(ids.len()).max(4);
            let data = match block_states.get("data") {
                Some(Value::LongArray(a)) => a.clone(),
                _ => return Err(AnvilError::BadFormat("data eksik veya yanlış tür")),
            };
            let per_long = 64 / bits as usize;
            let expected = SECTION_VOLUME.div_ceil(per_long);
            if data.len() != expected {
                return Err(AnvilError::BadFormat("data uzunluğu paletle uyuşmuyor"));
            }
            // NBT LongArray i64; paletted katman u64 ister.
            let data: Vec<u64> = data.into_iter().map(|v| v as u64).collect();
            chunk.sections[idx].blocks =
                PalettedContainer::from_network(bits, ids, data, SECTION_VOLUME, 4, 8);
        }
    }
    Ok(chunk)
}

/// İki chunk'ın blok blok aynı olduğunu doğrular (palet sırası önemsiz).
pub fn chunks_blocks_equal(a: &Chunk, b: &Chunk) -> bool {
    if a.pos != b.pos {
        return false;
    }
    for si in 0..SECTIONS_PER_CHUNK {
        for i in 0..SECTION_VOLUME {
            let av = a.sections[si].blocks.get(i);
            let bv = b.sections[si].blocks.get(i);
            if av != bv {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::BlockRegistry;

    fn mixed_chunk() -> Chunk {
        let mut c = Chunk::new_air(ChunkPos::new(3, -5));
        c.set_block(0, -64, 0, 1); // taş, section 0
        c.set_block(15, -64, 15, 33); // bedrock
        c.set_block(5, 100, 5, 8); // çim, section 10
        c.set_block(2, 10, 2, 4); // toprak, section 4
        c.set_block(15, 319, 15, 2); // granit, section 23
        // section 7'yi karışık doldur (data dizisi zorunlu olsun)
        for lx in 0..16 {
            for lz in 0..16 {
                for ly in 0..16 {
                    let state = if (lx + lz + ly) % 2 == 0 { 1 } else { 4 };
                    c.set_block(lx, MIN_Y + 7 * 16 + ly as i32, lz, state);
                }
            }
        }
        c
    }

    #[test]
    fn roundtrip_preserves_all_blocks() {
        let reg = BlockRegistry::skeleton();
        let c = mixed_chunk();
        let nbt = chunk_to_nbt(&c, &reg, 3955).unwrap();
        let back = chunk_from_nbt(&nbt, &reg).unwrap();
        assert_eq!(back.pos, c.pos);
        assert!(chunks_blocks_equal(&c, &back), "bloklar birebir aynı olmalı");
    }

    #[test]
    fn root_fields_written() {
        let reg = BlockRegistry::skeleton();
        let c = Chunk::new_air(ChunkPos::new(7, 9));
        let nbt = chunk_to_nbt(&c, &reg, 4242).unwrap();
        assert_eq!(nbt.get("xPos"), Some(&Value::Int(7)));
        assert_eq!(nbt.get("zPos"), Some(&Value::Int(9)));
        assert_eq!(nbt.get("yPos"), Some(&Value::Byte(-4)));
        assert_eq!(nbt.get("DataVersion"), Some(&Value::Int(4242)));
        assert_eq!(
            nbt.get("Status").and_then(Value::as_str),
            Some(STATUS_FULL)
        );
        assert_eq!(
            nbt.get("sections").and_then(Value::as_list).map(|l| l.len()),
            Some(SECTIONS_PER_CHUNK)
        );
    }

    #[test]
    fn single_value_section_has_no_data() {
        let reg = BlockRegistry::skeleton();
        // Tüm section 10'u taş yap (tek benzersiz state)
        let mut c = Chunk::new_air(ChunkPos::new(0, 0));
        for lx in 0..16 {
            for lz in 0..16 {
                for ly in 0..16 {
                    c.set_block(lx, MIN_Y + 10 * 16 + ly as i32, lz, 1);
                }
            }
        }
        let nbt = chunk_to_nbt(&c, &reg, 1).unwrap();
        let sections = nbt.get("sections").unwrap().as_list().unwrap();
        let sec10 = &sections[10];
        assert_eq!(sec10.get("Y"), Some(&Value::Byte(6))); // 10 - 4 = 6
        let bs = sec10.get("block_states").unwrap();
        let pal = bs.get("palette").unwrap().as_list().unwrap();
        assert_eq!(pal.len(), 1);
        assert!(bs.get("data").is_none(), "tek değerli bölümde data olmamalı");

        // Hava bölümü de data'sız
        let air_bs = sections[0].get("block_states").unwrap();
        assert!(air_bs.get("data").is_none());
    }

    #[test]
    fn mixed_section_data_uses_min_4_bits() {
        let reg = BlockRegistry::skeleton();
        let c = mixed_chunk();
        let nbt = chunk_to_nbt(&c, &reg, 1).unwrap();
        let sections = nbt.get("sections").unwrap().as_list().unwrap();
        // section 7: iki farklı state (1 ve 4) → bits 4 → 4096/16 = 256 long
        let bs = sections[7].get("block_states").unwrap();
        let pal = bs.get("palette").unwrap().as_list().unwrap();
        assert_eq!(pal.len(), 2, "air dışındaki iki state: 1 ve 4... + hava olmamalı");
        let data = match bs.get("data") {
            Some(Value::LongArray(d)) => d.clone(),
            other => panic!("data olmalı, bulundu: {other:?}"),
        };
        assert_eq!(data.len(), 256, "4 bit → long başına 16 entry");
    }

    #[test]
    fn unknown_block_errors() {
        let reg = BlockRegistry::skeleton();
        let c = Chunk::new_air(ChunkPos::new(0, 0));
        let mut nbt = chunk_to_nbt(&c, &reg, 1).unwrap();
        // sections[0] paletine sahte blok ekle
        if let Value::Compound(root) = &mut nbt {
            if let Some(Value::List(_, sections)) = root.get_mut("sections") {
                if let Value::Compound(sec) = &mut sections[0] {
                    if let Some(Value::Compound(bs)) = sec.get_mut("block_states") {
                        if let Some(Value::List(_, pal)) = bs.get_mut("palette") {
                            let mut entry = BTreeMap::new();
                            entry.insert(
                                "Name".to_string(),
                                Value::String("minecraft:uzay_bloku".to_string()),
                            );
                            pal.push(Value::Compound(entry));
                        }
                    }
                }
            }
        }
        let err = chunk_from_nbt(&nbt, &reg).unwrap_err();
        assert!(matches!(err, AnvilError::UnknownBlock(_)), "bulundu: {err:?}");
    }

    #[test]
    fn bad_y_errors() {
        let reg = BlockRegistry::skeleton();
        let c = Chunk::new_air(ChunkPos::new(0, 0));
        let mut nbt = chunk_to_nbt(&c, &reg, 1).unwrap();
        if let Value::Compound(root) = &mut nbt {
            if let Some(Value::List(_, sections)) = root.get_mut("sections") {
                if let Value::Compound(sec) = &mut sections[0] {
                    sec.insert("Y".to_string(), Value::Byte(127));
                }
            }
        }
        let err = chunk_from_nbt(&nbt, &reg).unwrap_err();
        assert!(matches!(err, AnvilError::BadFormat(_)), "bulundu: {err:?}");
    }

    #[test]
    fn biomes_written_single_valued() {
        let reg = BlockRegistry::skeleton();
        let c = Chunk::new_air(ChunkPos::new(0, 0));
        let nbt = chunk_to_nbt(&c, &reg, 1).unwrap();
        let sections = nbt.get("sections").unwrap().as_list().unwrap();
        let biomes = sections[0].get("biomes").unwrap();
        let pal = biomes.get("palette").unwrap().as_list().unwrap();
        assert_eq!(pal.len(), 1);
        assert_eq!(pal[0].as_str(), Some(DEFAULT_BIOME));
        assert!(biomes.get("data").is_none());
    }
}
