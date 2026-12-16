//! Dünya üretimi (worldgen) — parite hedefi: aynı seed → vanilla ile BİREBİR aynı chunk.
//!
//! Bu crate şimdilik iskelet: üretim altyapısı + düz dünya referansı.
//! Vanilla paritesi için perlin/overworld noise, biome seçimi, yapı üretimi
//! clean-room olarak protokol dokümanları + sunucu gözleminden birebir
//! uygulanacak (bkz. docs/CLEANROOM.md, docs/ROADMAP.md M4).

pub mod noise;
pub mod overworld;

use craftya_core::{Chunk, ChunkPos, Section, CHUNK_SIZE, MIN_Y};

/// Bir chunk'ı üretebilen jeneratör arayüzü.
pub trait WorldGenerator: Send + Sync {
    fn generate(&self, pos: ChunkPos) -> Chunk;
}

/// Test/diferansiyel referans için düz dünya:
/// -64 bedrock, sonrası taş/toprak/sürgün, üstü hava.
pub struct FlatWorld;

impl FlatWorld {
    const BEDROCK: u16 = 33;
    const STONE: u16 = 1;
    const DIRT: u16 = 4;
    const GRASS: u16 = 8;
}

impl WorldGenerator for FlatWorld {
    fn generate(&self, pos: ChunkPos) -> Chunk {
        let mut chunk = Chunk::new_air(pos);
        let surface = MIN_Y + 4; // -60
        for lx in 0..CHUNK_SIZE as usize {
            for lz in 0..CHUNK_SIZE as usize {
                chunk.set_block(lx, MIN_Y, lz, Self::BEDROCK);
                for y in (MIN_Y + 1)..surface {
                    chunk.set_block(lx, y, lz, Self::STONE);
                }
                for y in surface..(surface + 3) {
                    chunk.set_block(lx, y, lz, Self::DIRT);
                }
                chunk.set_block(lx, surface + 3, lz, Self::GRASS);
            }
        }
        chunk
    }
}

/// Chunk'ın boş (tamamen hava) section'larını atlanabilir kılacak yardımcı:
/// İlk sürüm için hava section sayımı protokol gönderiminde gerekli olacak.
pub fn is_air_section(section: &Section) -> bool {
    let p = section.blocks.palette();
    p.len() == 1 && p[0] == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use craftya_core::{SECTION_SIZE, SECTIONS_PER_CHUNK};

    #[test]
    fn flat_world_surface_and_bedrock() {
        let gen = FlatWorld;
        let c = gen.generate(ChunkPos::new(0, 0));
        // Katmanlar: -64 bedrock, -63..-61 taş, -60..-58 toprak, -57 çim, üstü hava.
        assert_eq!(c.block(0, -64, 0), FlatWorld::BEDROCK);
        assert_eq!(c.block(0, -61, 0), FlatWorld::STONE);
        assert_eq!(c.block(0, -60, 0), FlatWorld::DIRT);
        assert_eq!(c.block(0, -57, 0), FlatWorld::GRASS);
        assert_eq!(c.block(0, -56, 0), 0); // üstü hava
        assert_eq!(c.block(15, 319, 15), 0);
    }

    #[test]
    fn flat_world_is_deterministic() {
        let gen = FlatWorld;
        let a = gen.generate(ChunkPos::new(7, -3));
        let b = gen.generate(ChunkPos::new(7, -3));
        assert_eq!(a, b);
    }

    #[test]
    fn air_section_detection() {
        let c = Chunk::new_air(ChunkPos::new(0, 0));
        assert!(is_air_section(&c.sections[23]));
        let mut c2 = c.clone();
        c2.set_block(0, 319, 0, 1); // section 23'e taş
        assert!(!is_air_section(&c2.sections[23]));
        assert!(is_air_section(&c2.sections[0]));
    }

    #[test]
    fn section_count_helper_matches_core() {
        assert_eq!(SECTIONS_PER_CHUNK, 24);
        assert_eq!(SECTION_SIZE, 16);
    }
}
