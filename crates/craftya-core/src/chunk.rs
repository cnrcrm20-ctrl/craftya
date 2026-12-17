//! Chunk ve section veri yapıları.
//!
//! Vanilla overworld koordinat aralığı: Y in [-64, 320) → 24 section (16'er).
//! Section içinde blok indeksi sırası vanilla network biçimiyle aynı:
//!   idx = (y & 15) << 8 | (z & 15) << 4 | (x & 15)

use crate::paletted::PalettedContainer;

/// Chunk kenarı (blok).
pub const CHUNK_SIZE: i32 = 16;
/// Section kenarı (blok).
pub const SECTION_SIZE: i32 = 16;
/// Bir section'daki blok sayısı.
pub const SECTION_VOLUME: usize = (SECTION_SIZE * SECTION_SIZE * SECTION_SIZE) as usize;
/// Overworld minimum Y (dahil).
pub const MIN_Y: i32 = -64;
/// Overworld maksimum Y (hariç).
pub const MAX_Y: i32 = 320;
/// Chunk başına section sayısı: (320 - -64) / 16 = 24.
pub const SECTIONS_PER_CHUNK: usize = ((MAX_Y - MIN_Y) / SECTION_SIZE) as usize;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ChunkPos(pub i32, pub i32);

impl ChunkPos {
    pub fn new(x: i32, z: i32) -> Self {
        Self(x, z)
    }

    /// Chunk koordinatından blok köşesi (dünya koordinatı).
    pub fn origin_block(&self) -> (i32, i32) {
        (self.0 * CHUNK_SIZE, self.1 * CHUNK_SIZE)
    }
}

/// 16x16x16 blok, paletli depolama.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub blocks: PalettedContainer,
}

impl Section {
    pub fn empty() -> Self {
        // Hava paletiyle başla (tek değer, bits=0 → 0 long).
        Self {
            blocks: PalettedContainer::blocks(0, SECTION_VOLUME),
        }
    }

    #[inline]
    pub fn index(lx: usize, ly: usize, lz: usize) -> usize {
        debug_assert!(lx < 16 && ly < 16 && lz < 16);
        (ly << 8) | (lz << 4) | lx
    }

    pub fn get(&self, lx: usize, ly: usize, lz: usize) -> u16 {
        self.blocks.get(Self::index(lx, ly, lz))
    }

    pub fn set(&mut self, lx: usize, ly: usize, lz: usize, state: u16) {
        self.blocks.set(Self::index(lx, ly, lz), state);
    }
}

/// 24 section'lık chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub pos: ChunkPos,
    pub sections: Vec<Section>,
}

impl Chunk {
    pub fn new_air(pos: ChunkPos) -> Self {
        Self {
            pos,
            sections: (0..SECTIONS_PER_CHUNK).map(|_| Section::empty()).collect(),
        }
    }

    /// Dünya Y koordinatından section indeksi.
    #[inline]
    pub fn section_index(world_y: i32) -> usize {
        assert!(
            (MIN_Y..MAX_Y).contains(&world_y),
            "Y {world_y} overworld aralığında değil"
        );
        ((world_y - MIN_Y) / SECTION_SIZE) as usize
    }

    /// Chunk-local (x, z) 0..16, dünya Y.
    pub fn block(&self, lx: usize, world_y: i32, lz: usize) -> u16 {
        assert!(lx < 16 && lz < 16, "chunk-local x/z 0..16 olmalı");
        let si = Self::section_index(world_y);
        let ly = ((world_y - MIN_Y) % SECTION_SIZE) as usize;
        self.sections[si].get(lx, ly, lz)
    }

    pub fn set_block(&mut self, lx: usize, world_y: i32, lz: usize, state: u16) {
        assert!(lx < 16 && lz < 16, "chunk-local x/z 0..16 olmalı");
        let si = Self::section_index(world_y);
        let ly = ((world_y - MIN_Y) % SECTION_SIZE) as usize;
        self.sections[si].set(lx, ly, lz, state);
    }

    /// Bölgesel köşe (chunk origin'inden itibaren) blok oku — dünya koordinatıyla.
    pub fn block_at_world(&self, wx: i32, wy: i32, wz: i32) -> u16 {
        let (ox, oz) = self.pos.origin_block();
        self.block((wx - ox) as usize, wy, (wz - oz) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overworld_section_count_is_24() {
        assert_eq!(SECTIONS_PER_CHUNK, 24);
        assert_eq!((MAX_Y - MIN_Y) % SECTION_SIZE, 0);
    }

    #[test]
    fn section_index_boundaries() {
        assert_eq!(Chunk::section_index(-64), 0);
        assert_eq!(Chunk::section_index(-49), 0);
        assert_eq!(Chunk::section_index(-48), 1);
        assert_eq!(Chunk::section_index(319), 23);
    }

    #[test]
    #[should_panic]
    fn section_index_out_of_world_panics() {
        Chunk::section_index(-65);
    }

    #[test]
    fn block_set_get_across_sections() {
        let mut c = Chunk::new_air(ChunkPos::new(3, -5));
        // Negatif Y dahil üç ayrı section'a yaz.
        c.set_block(0, -64, 0, 1); // section 0
        c.set_block(15, -1, 15, 2); // section 3 (son blok)
        c.set_block(5, 100, 5, 3); // section 10
        c.set_block(5, 319, 5, 4); // section 23

        assert_eq!(c.block(0, -64, 0), 1);
        assert_eq!(c.block(15, -1, 15), 2);
        assert_eq!(c.block(5, 100, 5), 3);
        assert_eq!(c.block(5, 319, 5), 4);
        // Diğerleri hava.
        assert_eq!(c.block(1, -64, 0), 0);
        assert_eq!(c.block(5, 101, 5), 0);
    }

    #[test]
    fn index_layout_matches_network_order() {
        // idx = y<<8 | z<<4 | x sırası protokol dokümanıyla aynı olmalı.
        assert_eq!(Section::index(0, 0, 0), 0);
        assert_eq!(Section::index(1, 0, 0), 1);
        assert_eq!(Section::index(0, 0, 1), 16);
        assert_eq!(Section::index(0, 1, 0), 256);
        assert_eq!(Section::index(15, 15, 15), 4095);
    }

    #[test]
    fn chunk_origin_maps_world_coords() {
        let mut c = Chunk::new_air(ChunkPos::new(3, -5));
        let (ox, oz) = c.pos.origin_block();
        assert_eq!((ox, oz), (48, -80));
        c.set_block(2, 10, 4, 9);
        assert_eq!(c.block_at_world(ox + 2, 10, oz + 4), 9);
    }
}
