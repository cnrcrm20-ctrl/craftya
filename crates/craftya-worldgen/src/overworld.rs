//! Overworld dünya üretimi — seed'li, deterministik, Vanilla tarzı katmanlar.
//!
//! Bu M4a temelidir: kıta/tepe formu, deniz seviyesi, katmanlar ve ağaçlar.
//! Vanilla BİREBİR paritesi (aynı seed → aynı chunk) M4b'de gelecek:
//! gürültü algoritmaları, biyom haritası, mağaralar, yapılar clean-room
//! olarak vanilla davranışına göre ayarlanacak.

use craftya_core::{Chunk, ChunkPos, MAX_Y, MIN_Y};

use crate::noise::{Perlin2, SplitMix64};
use crate::WorldGenerator;

/// Deniz seviyesi (vanilla overworld: 63).
pub const SEA_LEVEL: i32 = 63;

// Blok state id'leri — BlockRegistry::skeleton ile eşleşir.
const BEDROCK: u16 = 33;
const STONE: u16 = 1;
const DIRT: u16 = 4;
const GRASS: u16 = 8;
const WATER: u16 = 9999; // placeholder — registry'ye eklenecek
const SAND: u16 = 9998; // placeholder — registry'ye eklenecek
const OAK_LOG: u16 = 9997; // placeholder
const OAK_LEAVES: u16 = 9996; // placeholder

pub struct Overworld {
    pub seed: u64,
    continent: Perlin2,
    hills: Perlin2,
    detail: Perlin2,
}

impl Overworld {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            continent: Perlin2::new(seed ^ 0xC011_1E7),
            hills: Perlin2::new(seed ^ 0x1111_1111),
            detail: Perlin2::new(seed ^ 0xDE7A_11),
        }
    }

    /// Bir dünya sütununun yüzey yüksekliği.
    pub fn height_at(&self, wx: i32, wz: i32) -> i32 {
        let x = wx as f64;
        let z = wz as f64;
        // Büyük ölçek kıta formu + tepeler + ince detay
        let base = self.continent.fbm(x / 384.0, z / 384.0, 4, 2.0, 0.5);
        let hills = self.hills.fbm(x / 96.0, z / 96.0, 4, 2.0, 0.5);
        let detail = self.detail.noise(x / 24.0, z / 24.0);
        let h = 62.0 + base * 34.0 + hills * 14.0 + detail * 4.0;
        (h.round() as i32).clamp(MIN_Y + 10, MAX_Y - 40)
    }

    fn column_hash(&self, wx: i32, wz: i32) -> u64 {
        let mut rng = SplitMix64::new(
            self.seed
                ^ (wx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (wz as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F),
        );
        rng.next_u64()
    }
}

impl WorldGenerator for Overworld {
    fn generate(&self, pos: ChunkPos) -> Chunk {
        let mut chunk = Chunk::new_air(pos);
        let (ox, oz) = pos.origin_block();

        for lx in 0..16i32 {
            for lz in 0..16i32 {
                let wx = ox + lx;
                let wz = oz + lz;
                let h = self.height_at(wx, wz);

                // Katmanlar: bedrock → taş → toprak → yüzey
                for y in MIN_Y..=h {
                    let state = if y == MIN_Y {
                        BEDROCK
                    } else if y > h - 4 {
                        if h <= SEA_LEVEL + 1 {
                            SAND // kumsal / su altı yüzey
                        } else {
                            DIRT
                        }
                    } else {
                        STONE
                    };
                    chunk.set_block(lx as usize, y, lz as usize, state);
                }
                // Yüzey çimi (su altında değilse)
                if h > SEA_LEVEL && h >= MIN_Y {
                    chunk.set_block(lx as usize, h, lz as usize, GRASS);
                }
                // Deniz dolgusu
                if h < SEA_LEVEL {
                    for y in (h + 1)..=SEA_LEVEL {
                        chunk.set_block(lx as usize, y, lz as usize, WATER);
                    }
                }

                // Ağaç: deterministik, yüzey kuru ve çimliyse
                if h > SEA_LEVEL + 1 && chunk.block(lx as usize, h, lz as usize) == GRASS {
                    let hash = self.column_hash(wx, wz);
                    if hash % 64 == 0 {
                        place_oak(&mut chunk, lx, lz, h, hash);
                    }
                }
            }
        }
        chunk
    }
}

/// Basit meşe: 4-5 gövde + yaprak kümesi.
fn place_oak(chunk: &mut Chunk, lx: i32, lz: i32, h: i32, hash: u64) {
    let trunk_h = 4 + (hash % 2) as i32;
    for y in (h + 1)..=(h + trunk_h) {
        if y < MAX_Y {
            chunk.set_block(lx as usize, y, lz as usize, OAK_LOG);
        }
    }
    let top = h + trunk_h;
    for dy in -2..=1i32 {
        let y = top + dy;
        if y < MIN_Y || y >= MAX_Y {
            continue;
        }
        let radius: i32 = if dy >= 0 { 1 } else { 2 };
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                if dx == 0 && dz == 0 && dy <= 0 {
                    continue; // gövde boşluğu
                }
                if dx.abs() == radius && dz.abs() == radius && dy == 1 {
                    continue; // köşeleri kırp
                }
                let px = lx + dx;
                let pz = lz + dz;
                if (0..16).contains(&px) && (0..16).contains(&pz) {
                    let cur = chunk.block(px as usize, y, pz as usize);
                    if cur == 0 {
                        chunk.set_block(px as usize, y, pz as usize, OAK_LEAVES);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gen(seed: u64) -> Overworld {
        Overworld::new(seed)
    }

    #[test]
    fn deterministic_same_seed() {
        let g = gen(2024);
        let a = g.generate(ChunkPos::new(4, -7));
        let b = g.generate(ChunkPos::new(4, -7));
        assert_eq!(a, b, "aynı seed → aynı chunk");
    }

    #[test]
    fn different_seed_differs() {
        let a = gen(1).generate(ChunkPos::new(0, 0));
        let b = gen(2).generate(ChunkPos::new(0, 0));
        assert_ne!(a, b, "farklı seed → farklı dünya");
    }

    #[test]
    fn bedrock_floor_always_present() {
        let g = gen(99);
        let c = g.generate(ChunkPos::new(0, 0));
        for lx in 0..16 {
            for lz in 0..16 {
                assert_eq!(c.block(lx, MIN_Y, lz), BEDROCK, "bedrock tabanı");
            }
        }
    }

    #[test]
    fn surface_layers_sensible() {
        let g = gen(555);
        let c = g.generate(ChunkPos::new(3, 3));
        let mut checked = 0;
        for lx in 0..16 {
            for lz in 0..16 {
                // Yüzeyi bul: yukarı doğru ilk hava bloğunun altı
                let mut y = MAX_Y - 1;
                while y > MIN_Y && c.block(lx, y, lz) == 0 {
                    y -= 1;
                }
                if y <= MIN_Y {
                    continue;
                }
                let surf = c.block(lx, y, lz);
                assert!(
                    surf == GRASS || surf == SAND || surf == WATER || surf == OAK_LOG || surf == OAK_LEAVES,
                    "beklenmeyen yüzey state={surf} at ({lx},{y},{lz})"
                );
                // Yüzeyin 1 altı toprak/taş olmalı (ağaç gövdesi değilse)
                if surf == GRASS || surf == SAND {
                    let below = c.block(lx, y - 1, lz);
                    assert!(
                        below == DIRT || below == STONE || below == SAND,
                        "yüzey altı katman bozuk: {below}"
                    );
                }
                checked += 1;
            }
        }
        assert!(checked > 100, "yeterince sütun kontrol edildi");
    }

    #[test]
    fn water_fills_below_sea_level() {
        let g = gen(31337);
        // Deniz bulmak için birkaç chunk tara
        let mut found_water = false;
        for cx in -3..3 {
            for cz in -3..3 {
                let c = g.generate(ChunkPos::new(cx, cz));
                for lx in 0..16 {
                    for lz in 0..16 {
                        if c.block(lx, SEA_LEVEL, lz) == WATER {
                            found_water = true;
                            // Su varsa yüzey deniz seviyesinin altında olmalı
                            let mut y = SEA_LEVEL;
                            while y > MIN_Y && c.block(lx, y, lz) == WATER {
                                y -= 1;
                            }
                            assert!(y < SEA_LEVEL, "su sütunu tabanı mantıklı");
                        }
                    }
                }
                if found_water {
                    break;
                }
            }
            if found_water {
                break;
            }
        }
        assert!(found_water, "yakınlarda deniz bulunmalı");
    }

    #[test]
    fn height_within_world_bounds() {
        let g = gen(7);
        for i in -500..500 {
            let h = g.height_at(i * 7, i * -13);
            assert!(h > MIN_Y && h < MAX_Y, "yükseklik sınır dışı: {h}");
        }
    }

    #[test]
    fn trees_are_deterministic() {
        let g = gen(4242);
        let a = g.generate(ChunkPos::new(10, 10));
        let b = g.generate(ChunkPos::new(10, 10));
        assert_eq!(a, b, "ağaçlar dahil tam eşitlik");

        // 8×8 chunk alanında en az bir ağaç olmalı (hash % 64 ≈ sütun başına 1/64)
        let mut any_tree = false;
        'search: for cx in 0..8 {
            for cz in 0..8 {
                let c = g.generate(ChunkPos::new(cx, cz));
                for y in (SEA_LEVEL + 1)..MAX_Y {
                    for lx in 0..16 {
                        for lz in 0..16 {
                            if c.block(lx, y, lz) == OAK_LOG {
                                any_tree = true;
                                break 'search;
                            }
                        }
                    }
                }
            }
        }
        assert!(any_tree, "8×8 chunk alanında en az bir ağaç olmalı");
    }
}
