//! M6: Voxel raycast (DDA) — Amanatides & Woo tarzı ızgara tarama.
//!
//! Kamera yönünden ilk dolu bloğa kadar tarar; kırma/yerleştirme hedefi
//! buradan gelir. Su ve hava varsayılan olarak saydamdır (geçilir).

use std::collections::HashMap;

use crate::chunk::{Chunk, ChunkPos, MAX_Y, MIN_Y};

/// Raycast'in vurduğu blok.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// Vurulan yüzün dış normali (ör. üst yüz → (0, 1, 0)).
    /// Bloğun içinde başlanırsa (0, 0, 0).
    pub normal: (i32, i32, i32),
    /// Orijinden itibaren mesafe (birimli yön varsayılır).
    pub distance: f64,
}

/// Raycast'in sorgulayabildiği dünya.
pub trait BlockQuery {
    fn block_at(&self, x: i32, y: i32, z: i32) -> u16;
}

impl BlockQuery for Chunk {
    fn block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        // Chunk sınırları dışında hava — panik yok.
        let (ox, oz) = self.pos.origin_block();
        let (lx, lz) = (x - ox, z - oz);
        if !(0..16).contains(&lx) || !(0..16).contains(&lz) || y < MIN_Y || y >= MAX_Y {
            return 0;
        }
        self.block(lx as usize, y, lz as usize)
    }
}

impl BlockQuery for HashMap<ChunkPos, Chunk> {
    fn block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        let (cx, cz) = (x.div_euclid(16), z.div_euclid(16));
        match self.get(&ChunkPos::new(cx, cz)) {
            Some(c) => c.block_at(x, y, z),
            None => 0,
        }
    }
}

/// Varsayılan katı kuralı: hava (0) ve su (9999) saydam.
pub fn is_solid_default(state: u16) -> bool {
    state != 0 && state != 9999
}

/// `origin + dir * t` boyunca tarama. `dir` birimlenebilir; `max_dist` sınırı.
pub fn raycast<Q: BlockQuery>(
    world: &Q,
    origin: (f64, f64, f64),
    dir: (f64, f64, f64),
    max_dist: f64,
) -> Option<RayHit> {
    raycast_with(world, origin, dir, max_dist, is_solid_default)
}

/// Özelleştirilebilir katı kuralı ile raycast.
pub fn raycast_with<Q: BlockQuery>(
    world: &Q,
    origin: (f64, f64, f64),
    dir: (f64, f64, f64),
    max_dist: f64,
    is_solid: impl Fn(u16) -> bool,
) -> Option<RayHit> {
    let (ox, oy, oz) = origin;
    let (dx, dy, dz) = dir;
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    if len < 1e-9 || max_dist <= 0.0 {
        return None;
    }
    let (dx, dy, dz) = (dx / len, dy / len, dz / len);

    let mut x = ox.floor() as i32;
    let mut y = oy.floor() as i32;
    let mut z = oz.floor() as i32;

    let step_x = if dx > 0.0 { 1 } else { -1 };
    let step_y = if dy > 0.0 { 1 } else { -1 };
    let step_z = if dz > 0.0 { 1 } else { -1 };

    let t_delta_x = if dx != 0.0 { (1.0 / dx).abs() } else { f64::INFINITY };
    let t_delta_y = if dy != 0.0 { (1.0 / dy).abs() } else { f64::INFINITY };
    let t_delta_z = if dz != 0.0 { (1.0 / dz).abs() } else { f64::INFINITY };

    let next_bound = |p: i32, o: f64, d: f64, step: i32| -> f64 {
        if d == 0.0 {
            f64::INFINITY
        } else if step > 0 {
            (p as f64 + 1.0 - o) / d
        } else {
            (p as f64 - o) / d
        }
    };
    let mut t_max_x = next_bound(x, ox, dx, step_x);
    let mut t_max_y = next_bound(y, oy, dy, step_y);
    let mut t_max_z = next_bound(z, oz, dz, step_z);

    let mut normal = (0i32, 0i32, 0i32);
    let mut dist = 0.0f64;

    // Sonsuz döngü emniyeti: her adımda t arttığı için max_dist'de kesilir.
    loop {
        if is_solid(world.block_at(x, y, z)) {
            return Some(RayHit { x, y, z, normal, distance: dist });
        }
        if t_max_x <= t_max_y && t_max_x <= t_max_z {
            if t_max_x > max_dist {
                return None;
            }
            dist = t_max_x;
            x += step_x;
            t_max_x += t_delta_x;
            normal = (-step_x, 0, 0);
        } else if t_max_y <= t_max_z {
            if t_max_y > max_dist {
                return None;
            }
            dist = t_max_y;
            y += step_y;
            t_max_y += t_delta_y;
            normal = (0, -step_y, 0);
        } else {
            if t_max_z > max_dist {
                return None;
            }
            dist = t_max_z;
            z += step_z;
            t_max_z += t_delta_z;
            normal = (0, 0, -step_z);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall_chunk() -> Chunk {
        let mut c = Chunk::new_air(ChunkPos::new(0, 0));
        for y in 60..68 {
            for lz in 0..4 {
                for lx in 0..4 {
                    c.set_block(lx, y, lz, 1);
                }
            }
        }
        c
    }

    #[test]
    fn hits_wall_front_face() {
        let c = wall_chunk();
        // +Z yönünde ilerle, duvar lz=0'da → ilk yüz z=-1 dış normali (0,0,-1)
        let hit = raycast(&c, (0.5, 64.5, -5.0), (0.0, 0.0, 1.0), 32.0).unwrap();
        assert_eq!((hit.x, hit.y, hit.z), (0, 64, 0));
        assert_eq!(hit.normal, (0, 0, -1));
        assert!((hit.distance - 5.0).abs() < 1e-9, "d={}", hit.distance);
    }

    #[test]
    fn hits_wall_top_face_from_above() {
        let c = wall_chunk();
        let hit = raycast(&c, (2.5, 80.0, 2.5), (0.0, -1.0, 0.0), 32.0).unwrap();
        assert_eq!((hit.x, hit.y, hit.z), (2, 67, 2));
        assert_eq!(hit.normal, (0, 1, 0));
        // y=80'den duvarın üst sınırı y=68'e (bloklar 60..67) = 12 blok
        assert!((hit.distance - 12.0).abs() < 1e-9, "d={}", hit.distance);
    }

    #[test]
    fn sky_returns_none() {
        let c = wall_chunk();
        assert!(raycast(&c, (0.5, 64.5, -5.0), (0.0, 1.0, 0.0), 32.0).is_none());
    }

    #[test]
    fn starts_inside_block_gives_zero_normal() {
        let c = wall_chunk();
        let hit = raycast(&c, (1.5, 64.5, 1.5), (1.0, 0.0, 0.0), 8.0).unwrap();
        assert_eq!(hit.normal, (0, 0, 0));
        assert_eq!(hit.distance, 0.0);
    }

    #[test]
    fn water_is_transparent() {
        let mut c = wall_chunk();
        // Duvarın önüne su koy
        c.set_block(0, 64, 0, 9999);
        // Su hücresinden geçip duvarın gerisindeki... lz=0 su, lz=1 dolu
        let hit = raycast(&c, (0.5, 64.5, -3.0), (0.0, 0.0, 1.0), 32.0).unwrap();
        assert_eq!(hit.z, 1, "su atlanıp lz=1 vurulmalı");
        assert_eq!(hit.normal, (0, 0, -1));
    }

    #[test]
    fn crosses_chunk_boundary() {
        let mut world: HashMap<ChunkPos, Chunk> = HashMap::new();
        let mut a = Chunk::new_air(ChunkPos::new(0, 0));
        a.set_block(15, 64, 0, 1); // x=15 (chunk 0 kenarı)
        world.insert(ChunkPos::new(0, 0), a);
        let mut b = Chunk::new_air(ChunkPos::new(1, 0));
        b.set_block(0, 64, 0, 1); // x=16 (chunk 1 başı)
        world.insert(ChunkPos::new(1, 0), b);
        // x=15'te durur (daha yakın)
        let hit = raycast(&world, (10.5, 64.5, 0.5), (1.0, 0.0, 0.0), 32.0).unwrap();
        assert_eq!(hit.x, 15);
        // Kenar boşsa chunk dışına çıkınca hava (None)
        let miss = raycast(&world, (10.5, 70.5, 0.5), (1.0, 0.0, 0.0), 32.0);
        assert!(miss.is_none());
    }

    #[test]
    fn diagonal_covers_equal_steps() {
        let c = wall_chunk();
        let hit = raycast(&c, (-1.5, 70.0, -1.5), (1.0, -1.0, 1.0), 64.0).unwrap();
        // çapraz yolda herhangi bir dolu hücreye değmeli
        assert!(hit.distance > 0.0);
    }
}
