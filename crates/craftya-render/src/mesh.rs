//! Chunk → üçgen mesh üretimi: görünmeyen yüzleri eleme (face culling),
//! atlas UV'leri ve yüz başına basit aydınlatma.
//!
//! M5b: Mesh'ler OPACİT ve SU olarak ayrılır — su kendi animasyonlu
//! şerit dokusuyla ayrı (harmanlanmış) geçişte çizilir.

use craftya_core::{Chunk, MIN_Y, SECTION_SIZE};

use crate::texture_map::{uv_rect, Atlas, FaceClass};

/// Su blok state id'si.
pub const WATER_STATE: u16 = 9999;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub light: f32,
}

#[derive(Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Chunk mesh'i: opak + su ayrımı.
#[derive(Debug, Default)]
pub struct ChunkMeshes {
    pub opaque: Mesh,
    pub water: Mesh,
}

impl ChunkMeshes {
    /// Testler/ basit kullanım için iki mesh'i birleştirir.
    pub fn combined(self) -> Mesh {
        merge_meshes(vec![self.opaque, self.water])
    }

    pub fn is_empty(&self) -> bool {
        self.opaque.vertices.is_empty() && self.water.vertices.is_empty()
    }
}

struct Face {
    dir: [i32; 3],
    /// Blok-local köşeler (0..1), quad: [0,1,2, 0,2,3].
    corners: [[f32; 3]; 4],
    light: f32,
}

/// Kenar köşe UV'leri: sol-alt, sağ-alt, sağ-üst, sol-üst (v=0 üstte).
const CORNER_UV: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

const FACES: [Face; 6] = [
    Face {
        dir: [1, 0, 0],
        corners: [[1.0, 0.0, 1.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0]],
        light: 0.6,
    },
    Face {
        dir: [-1, 0, 0],
        corners: [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0]],
        light: 0.6,
    },
    Face {
        dir: [0, 1, 0],
        corners: [[0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        light: 1.0,
    },
    Face {
        dir: [0, -1, 0],
        corners: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        light: 0.5,
    },
    Face {
        dir: [0, 0, 1],
        corners: [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]],
        light: 0.8,
    },
    Face {
        dir: [0, 0, -1],
        corners: [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
        light: 0.8,
    },
];

/// Komşu state (chunk sınırları dışında hava). Section içi komşular doğrudan
/// okunur; yalnız section kenarında section indeksi değiştirilir.
fn neighbor_state(
    chunk: &Chunk,
    section_index: usize,
    lx: usize,
    ly: usize,
    lz: usize,
    dir: [i32; 3],
) -> u16 {
    let nx = lx as i32 + dir[0];
    let ny = ly as i32 + dir[1];
    let nz = lz as i32 + dir[2];
    if nx < 0 || nx >= 16 || nz < 0 || nz >= 16 {
        return 0;
    }
    let (neighbor_section, neighbor_y) = if ny < 0 {
        let Some(si) = section_index.checked_sub(1) else {
            return 0;
        };
        (si, 15)
    } else if ny >= 16 {
        let si = section_index + 1;
        if si >= chunk.sections.len() {
            return 0;
        }
        (si, 0)
    } else {
        (section_index, ny as usize)
    };
    chunk.sections[neighbor_section].get(nx as usize, neighbor_y, nz as usize)
}

/// Yüz görünür mü? Kurallar:
/// - Su: sadece havaya bakan yüzü çizilir (iç/dış su yüzeyleri elelenir).
/// - Katı: hava VEYA su komşusunda yüz çizilir (su altı bloklar görünür).
fn face_visible(current: u16, neighbor: u16) -> bool {
    if current == WATER_STATE {
        neighbor == 0
    } else {
        neighbor == 0 || neighbor == WATER_STATE
    }
}

fn face_class(dir: [i32; 3]) -> FaceClass {
    if dir[1] == 1 {
        FaceClass::Top
    } else if dir[1] == -1 {
        FaceClass::Bottom
    } else {
        FaceClass::Side
    }
}

/// Bir chunk'ın mesh'ini üretir (chunk dünya koordinatına göre kaydırılır).
/// Su yüzeleri ayrı `water` mesh'ine, UV'ler YEREL kare uzayında (0..1) gider.
pub fn build_chunk_meshes(chunk: &Chunk, atlas: &Atlas) -> ChunkMeshes {
    let (ox, _, oz) = {
        let (x, z) = chunk.pos.origin_block();
        (x as f32, 0.0, z as f32)
    };
    let mut out = ChunkMeshes::default();

    // Boş section'ları palette metadata'sından ele: worldgen'de büyük
    // dikey aralıklar tamamen hava olduğundan aynı mesh'i çok daha az blok
    // erişimiyle üretiriz. Dolu section'larda sıralama yine Y/Z/X ile aynı.
    for (section_index, section) in chunk.sections.iter().enumerate() {
        if section.blocks.bits() == 0 && section.blocks.palette().first() == Some(&0) {
            continue;
        }
        for ly in 0..SECTION_SIZE {
            let y = MIN_Y + section_index as i32 * SECTION_SIZE + ly;
            for lz in 0..16 {
                for lx in 0..16 {
                    let cur = section.get(lx, ly as usize, lz);
                    if cur == 0 {
                        continue;
                    }
                    let is_water = cur == WATER_STATE;
                    for face in FACES.iter() {
                        let nb = neighbor_state(chunk, section_index, lx, ly as usize, lz, face.dir);
                        if !face_visible(cur, nb) {
                            continue;
                        }
                        let rect = if is_water {
                            [0.0, 0.0, 1.0, 1.0]
                        } else {
                            uv_rect(cur, face_class(face.dir), atlas)
                        };
                        let target = if is_water {
                            &mut out.water
                        } else {
                            &mut out.opaque
                        };
                        let base = target.vertices.len() as u32;
                        for (ci, corner) in face.corners.iter().enumerate() {
                            let cu = CORNER_UV[ci];
                            let u = rect[0] + cu[0] * (rect[2] - rect[0]);
                            let v = rect[1] + cu[1] * (rect[3] - rect[1]);
                            target.vertices.push(Vertex {
                                position: [
                                    ox + lx as f32 + corner[0],
                                    y as f32 + corner[1],
                                    oz + lz as f32 + corner[2],
                                ],
                                uv: [u, v],
                                light: face.light,
                            });
                        }
                        target.indices.extend_from_slice(&[
                            base,
                            base + 1,
                            base + 2,
                            base,
                            base + 2,
                            base + 3,
                        ]);
                    }
                }
            }
        }
    }
    out
}

/// Birden fazla chunk'ın mesh'ini birleştirir (opak/su ayrı kalır).
pub fn merge_chunk_meshes(parts: Vec<ChunkMeshes>) -> ChunkMeshes {
    let mut opaque = Vec::with_capacity(parts.len());
    let mut water = Vec::with_capacity(parts.len());
    for p in parts {
        opaque.push(p.opaque);
        water.push(p.water);
    }
    ChunkMeshes {
        opaque: merge_meshes(opaque),
        water: merge_meshes(water),
    }
}

/// Birden fazla chunk'ı tek mesh'e birleştirir.
pub fn merge_meshes(parts: Vec<Mesh>) -> Mesh {
    let mut out = Mesh::default();
    for p in parts {
        let base = out.vertices.len() as u32;
        out.vertices.extend(p.vertices);
        out.indices.extend(p.indices.iter().map(|i| i + base));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture_map::{build_atlas, Atlas};
    use craftya_core::ChunkPos;

    fn test_atlas() -> Atlas {
        build_atlas(&craftya_assets::AssetIndex::load("/tmp/craftya-atlas-yok").unwrap())
            .unwrap_or_else(|_| Atlas::placeholder())
    }

    #[test]
    fn empty_chunk_has_no_geometry() {
        let chunk = Chunk::new_air(ChunkPos::new(0, 0));
        let m = build_chunk_meshes(&chunk, &test_atlas());
        assert!(m.is_empty());
    }

    #[test]
    fn single_block_emits_six_faces() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        chunk.set_block(8, 100, 8, 1);
        let mesh = build_chunk_meshes(&chunk, &test_atlas()).combined();
        assert_eq!(mesh.vertices.len(), 6 * 4, "6 yüz × 4 köşe");
        assert_eq!(mesh.indices.len(), 6 * 6, "6 yüz × 6 indeks");
        for v in &mesh.vertices {
            assert!(v.position[1] >= 100.0 && v.position[1] <= 101.0);
            assert!(v.light > 0.0 && v.light <= 1.0);
        }
    }

    #[test]
    fn adjacent_blocks_cull_shared_faces() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        chunk.set_block(8, 100, 8, 1);
        chunk.set_block(8, 101, 8, 1);
        let mesh = build_chunk_meshes(&chunk, &test_atlas()).combined();
        assert_eq!(mesh.vertices.len(), 10 * 4, "paylaşılan yüzler elenmeli");
    }

    #[test]
    fn adjacent_blocks_across_section_boundary_cull_shared_face() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        chunk.set_block(8, -49, 8, 1);
        chunk.set_block(8, -48, 8, 1);
        let mesh = build_chunk_meshes(&chunk, &test_atlas()).combined();
        assert_eq!(mesh.vertices.len(), 10 * 4);
        assert_eq!(mesh.indices.len(), 10 * 6);
    }

    #[test]
    fn fully_surrounded_block_emits_nothing() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        let (x, y, z) = (5i32, 100, 5i32);
        chunk.set_block(x as usize, y, z as usize, 1);
        for dx in -1i32..=1 {
            for dy in -1i32..=1 {
                for dz in -1i32..=1 {
                    if dx != 0 || dy != 0 || dz != 0 {
                        chunk.set_block((x + dx) as usize, y + dy, (z + dz) as usize, 1);
                    }
                }
            }
        }
        let mesh = build_chunk_meshes(&chunk, &test_atlas()).combined();
        // 3×3×3 küpün dış yüzleri: 6 yüz × 9 quad = 54 (merkez blok 0 yüz)
        assert_eq!(mesh.vertices.len(), 54 * 4, "tam gömülü blok yüz üretmez");
    }

    #[test]
    fn water_goes_to_water_mesh_with_local_uv() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        chunk.set_block(8, 100, 8, WATER_STATE);
        chunk.set_block(9, 100, 8, WATER_STATE);
        let m = build_chunk_meshes(&chunk, &test_atlas());
        assert!(m.opaque.vertices.is_empty(), "su opak mesh'e girmemeli");
        // İki su bloğu: birbirine bakan yüzler elenir → 10 yüz
        assert_eq!(m.water.vertices.len(), 10 * 4);
        // UV'ler yerel kare uzayında
        for v in &m.water.vertices {
            assert!((0.0..=1.0).contains(&v.uv[0]) && (0.0..=1.0).contains(&v.uv[1]));
        }
    }

    #[test]
    fn glass_is_opaque_pass_cutout() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        chunk.set_block(8, 100, 8, 9994); // cam → discard ile opak geçişte
        let m = build_chunk_meshes(&chunk, &test_atlas());
        assert_eq!(m.opaque.vertices.len(), 6 * 4);
        assert!(m.water.vertices.is_empty());
    }

    #[test]
    fn merge_preserves_indices() {
        let mut a = Chunk::new_air(ChunkPos::new(0, 0));
        a.set_block(1, 50, 1, 1);
        let mut b = Chunk::new_air(ChunkPos::new(1, 0));
        b.set_block(1, 50, 1, 1);
        let atlas = test_atlas();
        let m1 = build_chunk_meshes(&a, &atlas);
        let v1 = m1.opaque.vertices.len();
        let merged = merge_chunk_meshes(vec![m1, build_chunk_meshes(&b, &atlas)]);
        assert_eq!(merged.opaque.vertices.len(), v1 * 2);
        assert!(merged
            .opaque
            .indices
            .iter()
            .all(|&i| (i as usize) < merged.opaque.vertices.len()));
        let max_x = merged
            .opaque
            .vertices
            .iter()
            .map(|v| v.position[0])
            .fold(f32::MIN, f32::max);
        assert!(max_x >= 17.0, "ikinci chunk kaydırılmış: {max_x}");
    }
}
