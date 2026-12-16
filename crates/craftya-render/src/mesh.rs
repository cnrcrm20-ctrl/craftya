//! Chunk → üçgen mesh üretimi: görünmeyen yüzleri eleme (face culling),
//! atlas UV'leri ve yüz başına basit aydınlatma.

use craftya_core::{Chunk, MAX_Y, MIN_Y};

use crate::texture_map::{uv_rect, Atlas, FaceClass};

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

/// Komşu state (chunk sınırları dışında hava).
fn neighbor_state(chunk: &Chunk, lx: i32, y: i32, lz: i32, dir: [i32; 3]) -> u16 {
    let nx = lx + dir[0];
    let ny = y + dir[1];
    let nz = lz + dir[2];
    if nx < 0 || nx >= 16 || nz < 0 || nz >= 16 || ny < MIN_Y || ny >= MAX_Y {
        return 0;
    }
    chunk.block(nx as usize, ny, nz as usize)
}

/// Yüz görünür mü? Kurallar:
/// - Su: sadece havaya bakan yüzü çizilir (iç/dış su yüzeyleri elelenir).
/// - Katı: hava VEYA su komşusunda yüz çizilir (su altı bloklar görünür).
fn face_visible(current: u16, neighbor: u16) -> bool {
    const WATER: u16 = 9999;
    if current == WATER {
        neighbor == 0
    } else {
        neighbor == 0 || neighbor == WATER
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
pub fn build_chunk_mesh(chunk: &Chunk, atlas: &Atlas) -> Mesh {
    let (ox, _, oz) = {
        let (x, z) = chunk.pos.origin_block();
        (x as f32, 0.0, z as f32)
    };
    let mut mesh = Mesh::default();

    for y in MIN_Y..MAX_Y {
        for lz in 0..16 {
            for lx in 0..16 {
                let cur = chunk.block(lx as usize, y, lz as usize);
                if cur == 0 {
                    continue;
                }
                for face in FACES.iter() {
                    let nb = neighbor_state(chunk, lx, y, lz, face.dir);
                    if !face_visible(cur, nb) {
                        continue;
                    }
                    let rect = uv_rect(cur, face_class(face.dir), atlas);
                    let base = mesh.vertices.len() as u32;
                    for (ci, corner) in face.corners.iter().enumerate() {
                        let cu = CORNER_UV[ci];
                        let u = rect[0] + cu[0] * (rect[2] - rect[0]);
                        let v = rect[1] + cu[1] * (rect[3] - rect[1]);
                        mesh.vertices.push(Vertex {
                            position: [
                                ox + lx as f32 + corner[0],
                                y as f32 + corner[1],
                                oz + lz as f32 + corner[2],
                            ],
                            uv: [u, v],
                            light: face.light,
                        });
                    }
                    mesh.indices
                        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                }
            }
        }
    }
    mesh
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
        // Boş AssetIndex ile atlas doku bulamaz → ama mesh testleri UV'den
        // bağımsız sayıları doğrular. Gerçek atlas integrasyon testi aşağıda.
        build_atlas(&craftya_assets::AssetIndex::load("/tmp/craftya-atlas-yok").unwrap())
            .unwrap_or_else(|_| Atlas::placeholder())
    }

    #[test]
    fn empty_chunk_has_no_geometry() {
        let chunk = Chunk::new_air(ChunkPos::new(0, 0));
        let mesh = build_chunk_mesh(&chunk, &test_atlas());
        assert!(mesh.vertices.is_empty());
        assert!(mesh.indices.is_empty());
    }

    #[test]
    fn single_block_emits_six_faces() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        chunk.set_block(8, 100, 8, 1); // ortada taş
        let mesh = build_chunk_mesh(&chunk, &test_atlas());
        assert_eq!(mesh.vertices.len(), 6 * 4, "6 yüz × 4 köşe");
        assert_eq!(mesh.indices.len(), 6 * 6, "6 yüz × 6 indeks");
        // Konumlar chunk yerel + (8,100,8) etrafında
        for v in &mesh.vertices {
            assert!(v.position[1] >= 100.0 && v.position[1] <= 101.0);
            assert!(v.light > 0.0 && v.light <= 1.0);
        }
    }

    #[test]
    fn adjacent_blocks_cull_shared_faces() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        chunk.set_block(8, 100, 8, 1);
        chunk.set_block(8, 101, 8, 1); // üst üste
        let mesh = build_chunk_mesh(&chunk, &test_atlas());
        // 12 yüz − 2 paylaşilan = 10
        assert_eq!(mesh.vertices.len(), 10 * 4, "paylaşılan yüzler elenmeli");
    }

    #[test]
    fn fully_surrounded_block_emits_nothing() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        let (x, y, z) = (5, 100, 5);
        chunk.set_block(x, y, z, 1);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if dx != 0 || dy != 0 || dz != 0 {
                        chunk.set_block((x + dx) as usize, y + dy, (z + dz) as usize, 1);
                    }
                }
            }
        }
        let mesh = build_chunk_mesh(&chunk, &test_atlas());
        // 7 blok: merkez 0, komşuların dışa bakan 5'er yüzü → 6×5 = 30
        assert_eq!(mesh.vertices.len(), 30 * 4, "tam gömülü blok yüz üretmez");
    }

    #[test]
    fn water_rule_culls_water_water_faces() {
        let mut chunk = Chunk::new_air(ChunkPos::new(0, 0));
        chunk.set_block(8, 100, 8, 9999); // su
        chunk.set_block(9, 100, 8, 9999); // bitişik su
        let mesh = build_chunk_mesh(&chunk, &test_atlas());
        // İki su bloğu: birbirine bakan yüzler elenir → 6+6−2 = 10 yüz
        assert_eq!(mesh.vertices.len(), 10 * 4);
    }

    #[test]
    fn merge_preserves_indices() {
        let mut a = Chunk::new_air(ChunkPos::new(0, 0));
        a.set_block(1, 50, 1, 1);
        let mut b = Chunk::new_air(ChunkPos::new(1, 0));
        b.set_block(1, 50, 1, 1);
        let atlas = test_atlas();
        let m1 = build_chunk_mesh(&a, &atlas);
        let m2 = build_chunk_mesh(&b, &atlas);
        let v1 = m1.vertices.len();
        let merged = merge_meshes(vec![m1, m2]);
        assert_eq!(merged.vertices.len(), v1 * 2);
        assert!(merged.indices.iter().all(|&i| (i as usize) < merged.vertices.len()));
        // İkinci chunk x=16 kaydırılmış olmalı
        let max_x = merged
            .vertices
            .iter()
            .map(|v| v.position[0])
            .fold(f32::MIN, f32::max);
        assert!(max_x >= 17.0, "ikinci chunk kaydırılmış: {max_x}");
    }
}
