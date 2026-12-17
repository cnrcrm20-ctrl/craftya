//! Chunk yükleme yöneticisi — M11.
//!
//! Oyuncu merkezli `(2·radius+1)²` istenen küme; `pending()` bütçe dahilinde
//! en yakın chunk'ları sırayla verir, `set_center` hareketle dışarıda
//! kalanları çıkarır. Dünya üretimi/render bu modülün dışına ait
//! (callback'siz tasarımla test edilebilir).

use std::collections::HashSet;

use crate::ChunkPos;

/// Oyuncu çevresindeki chunk akışını yönetir.
pub struct ChunkManager {
    /// Yarım kenar (radius): istenen toplam `(2·r+1)²`.
    radius: i32,
    /// Tek `pending` çağrısında döndürülecek en fazla yeni chunk sayısı.
    budget: usize,
    center: ChunkPos,
    loaded: HashSet<ChunkPos>,
}

impl ChunkManager {
    pub fn new(radius: i32, budget: usize) -> Self {
        Self {
            radius,
            budget: budget.max(1),
            center: ChunkPos::new(0, 0),
            loaded: HashSet::new(),
        }
    }

    pub fn radius(&self) -> i32 {
        self.radius
    }

    pub fn center(&self) -> ChunkPos {
        self.center
    }

    pub fn loaded_count(&self) -> usize {
        self.loaded.len()
    }

    pub fn is_loaded(&self, pos: ChunkPos) -> bool {
        self.loaded.contains(&pos)
    }

    /// İstenen küme boyutu: `(2·r+1)²`.
    pub fn desired_count(&self) -> usize {
        let side = (2 * self.radius + 1) as usize;
        side * side
    }

    /// Merkezi oyuncu konumuna taşı; yarıçap dışına çıkan yüklenmiş
    /// chunk'ları listede döndürür ve kümeden çıkarır.
    pub fn set_center(&mut self, player_x: f32, player_z: f32) -> Vec<ChunkPos> {
        self.center = ChunkPos::new(
            (player_x.div_euclid(16.0)) as i32,
            (player_z.div_euclid(16.0)) as i32,
        );
        let mut evicted = Vec::new();
        let (cx, cz) = (self.center.0, self.center.1);
        let r = self.radius;
        self.loaded.retain(|p| {
            let inside = (p.0 - cx).abs() <= r && (p.1 - cz).abs() <= r;
            if !inside {
                evicted.push(*p);
            }
            inside
        });
        evicted
    }

    /// İstenen ama henüz yüklenmemen chunk'ları en yakın önce sırasıyla,
    /// bütçe kadarında döndürür (henüz `mark_loaded` yapılmaz).
    pub fn pending(&self) -> Vec<ChunkPos> {
        let (cx, cz) = (self.center.0, self.center.1);
        let r = self.radius;
        let mut out: Vec<ChunkPos> = Vec::new();
        for dz in -r..=r {
            for dx in -r..=r {
                let p = ChunkPos::new(cx + dx, cz + dz);
                if !self.loaded.contains(&p) {
                    out.push(p);
                }
            }
        }
        // En yakın önce (Chebyshev + Öklid karışımı — kare halka sırası yeterli)
        out.sort_by_key(|p| {
            let dx = p.0 - cx;
            let dz = p.1 - cz;
            dx.abs().max(dz.abs())
        });
        out.truncate(self.budget);
        out
    }

    /// Üretilen chunk'ı yüklendi olarak işaretle.
    pub fn mark_loaded(&mut self, pos: ChunkPos) {
        self.loaded.insert(pos);
    }

    /// İstenen kümenin tamamı yüklendi mi?
    pub fn is_complete(&self) -> bool {
        self.loaded.len() == self.desired_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desired_counts_match_formula() {
        assert_eq!(ChunkManager::new(0, 8).desired_count(), 1);
        assert_eq!(ChunkManager::new(1, 8).desired_count(), 9);
        // LOD hedefi: r=16 → 33×33 = 1089 chunk (1024+ görüş)
        assert_eq!(ChunkManager::new(16, 8).desired_count(), 1089);
        assert_eq!(ChunkManager::new(48, 8).desired_count(), 9409);
    }

    #[test]
    fn center_follows_player_in_blocks() {
        let mut m = ChunkManager::new(2, 100);
        // (0..15) → chunk 0; (16..31) → chunk 1; (-1) → chunk -1
        m.set_center(7.0, 7.0);
        assert_eq!(m.center(), ChunkPos::new(0, 0));
        m.set_center(16.0, -1.0);
        assert_eq!(m.center(), ChunkPos::new(1, -1));
    }

    #[test]
    fn pending_is_budgeted_and_nearest_first() {
        let mut m = ChunkManager::new(3, 4);
        let p = m.pending();
        assert_eq!(p.len(), 4);
        // Merkez chunk en yakın: ilk eleman merkez olmalı (halka 0)
        assert_eq!(p[0], ChunkPos::new(0, 0));
        // Yüklenenler tekrar gelmez
        for pos in &p {
            m.mark_loaded(*pos);
        }
        let p2 = m.pending();
        assert_eq!(p2.len(), 4);
        assert!(p2.iter().all(|q| !p.contains(q)));
    }

    #[test]
    fn full_load_cycle_reaches_desired() {
        let mut m = ChunkManager::new(2, 100); // 25 chunk
        let mut guard = 0;
        while !m.is_complete() {
            let batch = m.pending();
            assert!(!batch.is_empty(), "pending boş ama tamamlanmadı");
            for pos in batch {
                m.mark_loaded(pos);
            }
            guard += 1;
            assert!(guard < 50, "döngü kapanmadı");
        }
        assert_eq!(m.loaded_count(), 25);
        assert!(m.pending().is_empty());
    }

    #[test]
    fn moving_player_evicts_outside_chunks() {
        let mut m = ChunkManager::new(1, 100);
        for pos in m.pending() {
            m.mark_loaded(pos);
        }
        assert_eq!(m.loaded_count(), 9);
        // Merkez (0,0) → (2,2): eski küme {-1..1}², yeni {1..3}² → kesişim {(1,1)}
        let evicted = m.set_center(40.0, 40.0); // 40/16 = 2
        assert_eq!(m.center(), ChunkPos::new(2, 2));
        assert_eq!(evicted.len(), 8);
        assert_eq!(m.loaded_count(), 1);
        assert!(!m.is_loaded(ChunkPos::new(0, 0)));
        assert!(m.is_loaded(ChunkPos::new(1, 1))); // kesişim — korundu
        // Yeni merkez chunk'ı henüz yüklenmedi → pending'te
        assert!(!m.is_loaded(ChunkPos::new(2, 2)));
        assert!(m.pending().contains(&ChunkPos::new(2, 2)));
    }

    #[test]
    fn eviction_returns_removed_positions() {
        let mut m = ChunkManager::new(2, 100);
        for pos in m.pending() {
            m.mark_loaded(pos);
        }
        assert_eq!(m.loaded_count(), 25);
        // Merkezi 3 chunk sağa kaydır: eski {-2..2}² → yeni {1..5}×{-2..2}
        // korunan: x∈{1,2} × z∈{-2..2} = 10 → evicted = 15
        let evicted = m.set_center(3.0 * 16.0 + 8.0, 8.0);
        assert_eq!(evicted.len(), 15);
        assert_eq!(m.loaded_count(), 10);
        assert!(!m.is_loaded(ChunkPos::new(-2, 0)));
        assert!(!m.is_loaded(ChunkPos::new(0, 0)));
        assert!(m.is_loaded(ChunkPos::new(1, 0)));
        assert!(m.is_loaded(ChunkPos::new(2, -2)));
        // Yeni chunk'lar henüz yüklenmedi
        assert!(!m.is_loaded(ChunkPos::new(3, 0)));
    }
}
