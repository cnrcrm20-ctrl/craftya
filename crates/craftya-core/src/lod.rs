//! Uzaklık tabanlı LOD (Level of Detail) — M11.
//!
//! Yakın chunk'lar tam detay (`Full`), uzak chunk'lar indirgenmiş (`Far`):
//! uygulama katmanı `Far` chunk'larda su geçişi gibi pahalı adımları atlar.
//! Veri indirgeme yardımcıları (`downsample_*`) biyom/yükseklik gridlerini
//! 16×16 → 8×8 olarak 4'lü bloklara düşürür.

/// LOD seviyesi.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LodLevel {
    /// Tam detay (yakın).
    Full,
    /// Uzak — pahalı geçişler atlanır, veri indirgenir.
    Far,
}

/// `Far` eşiği (chunk cinsinden, oyuncu-merkezli mesafe).
pub const FAR_DISTANCE_CHUNKS: f32 = 12.0;

/// Mesafe → LOD seviyesi. `dist_chunks` chunk cinsinden.
pub fn lod_level_for_distance(dist_chunks: f32) -> LodLevel {
    if dist_chunks >= FAR_DISTANCE_CHUNKS {
        LodLevel::Far
    } else {
        LodLevel::Full
    }
}

/// 16×16 yükseklik gridi → 8×8: her 2×2 bloğun maksimumu (silüet korunur).
pub fn downsample_heights(h: &[u16; 256]) -> [u16; 64] {
    let mut out = [0u16; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut m = 0u16;
            for dy in 0..2 {
                for dx in 0..2 {
                    m = m.max(h[(y * 2 + dy) * 16 + (x * 2 + dx)]);
                }
            }
            out[y * 8 + x] = m;
        }
    }
    out
}

/// 16×16 biyom gridi → 8×8: her 2×2 bloğun modu (çoğunluk), beraberlikte ilk.
pub fn downsample_biomes(b: &[u8; 256]) -> [u8; 64] {
    let mut out = [0u8; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut counts = [0u8; 4];
            let mut first = b[(y * 2) * 16 + (x * 2)];
            for dy in 0..2 {
                for dx in 0..2 {
                    let v = b[(y * 2 + dy) * 16 + (x * 2 + dx)];
                    // sınırlı biyom seti varsayımı: değerler 0..4 — değilse ilk'e say
                    if v < 4 {
                        counts[v as usize] += 1;
                    }
                }
            }
            let mut best = first;
            let mut best_n = 0u8;
            for (i, &n) in counts.iter().enumerate() {
                if n > best_n {
                    best_n = n;
                    best = i as u8;
                }
            }
            out[y * 8 + x] = best;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lod_thresholds() {
        assert_eq!(lod_level_for_distance(0.0), LodLevel::Full);
        assert_eq!(lod_level_for_distance(FAR_DISTANCE_CHUNKS - 0.1), LodLevel::Full);
        assert_eq!(lod_level_for_distance(FAR_DISTANCE_CHUNKS), LodLevel::Far);
        assert_eq!(lod_level_for_distance(100.0), LodLevel::Far);
    }

    #[test]
    fn downsample_heights_takes_max_of_2x2() {
        let mut h = [0u16; 256];
        h[0] = 10; // (0,0)
        h[1] = 30; // (1,0) → aynı blok
        h[16] = 20; // (0,1) → aynı blok
        let d = downsample_heights(&h);
        assert_eq!(d.len(), 64);
        assert_eq!(d[0], 30); // 2×2 maks
        assert_eq!(d[1], 0); // boş blok
        assert_eq!(d[63], 0);
    }

    #[test]
    fn downsample_heights_preserves_plateau() {
        let mut h = [5u16; 256];
        h[255] = 99;
        let d = downsample_heights(&h);
        assert!(d.iter().all(|&v| v == 5 || v == 99));
        assert_eq!(d[63], 99); // son hücre (15,15) → (7,7)
    }

    #[test]
    fn downsample_biomes_majority() {
        let mut b = [0u8; 256];
        // İlk 2×2: [1,1,1,0] → 1
        b[0] = 1;
        b[1] = 1;
        b[16] = 1;
        let d = downsample_biomes(&b);
        assert_eq!(d[0], 1);
        // Boş grid → çoğunluk 0
        let mut c = [3u8; 256];
        c[0] = 0;
        c[1] = 3;
        c[16] = 3;
        c[17] = 3;
        let d2 = downsample_biomes(&c);
        assert_eq!(d2[0], 3);
    }
}
