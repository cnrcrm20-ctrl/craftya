//! M4b: Parite diff aracı — vanilla kaydı ile kendi chunk'ımızı blok blok karşılaştırır.
//!
//! Kullanım akışı (clean-room parite stratejisi):
//! 1. Offline vanilla test sunucusundan chunk kaydı alınır (capture aracı — M4b canlı kısım).
//! 2. Aynı seed ile kendi `WorldGenerator`'ımızla chunk üretilir.
//! 3. `diff_chunks` iki `Chunk`'ı karşılaştırır; `diff_report` insan-okur rapor üretir.
//!
//! Bu mod Mojang kodu içermez; sadece kendi `Chunk` verimizle çalışır.

use crate::chunk::{Chunk, MAX_Y, MIN_Y};

/// Tek bir uyuşmaz blok.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockMismatch {
    /// Chunk içi X (0..16)
    pub lx: usize,
    /// Dünya Y
    pub world_y: i32,
    /// Chunk içi Z (0..16)
    pub lz: usize,
    pub vanilla: u16,
    pub ours: u16,
}

/// Diff sonucu. Raporda en fazla `mismatches.len()` kayıt tutulur;
/// toplam sayı `total_mismatches` ile ayrıca izlenir (rapor şişmesin).
#[derive(Debug, Default)]
pub struct ChunkDiff {
    /// Karşılaştırılan blok sayısı
    pub compared: usize,
    /// Bulunan toplam uyuşmazlık (kayıt listesi kırpılmış olabilir)
    pub total_mismatches: usize,
    /// İlk uyuşmazlıklar (sıralı, üst sınır `MAX_REPORTED`)
    pub mismatches: Vec<BlockMismatch>,
}

/// Raporda tutulacak maksimum uyuşmazlık kaydı.
pub const MAX_REPORTED: usize = 64;

impl ChunkDiff {
    pub fn equal(&self) -> bool {
        self.total_mismatches == 0
    }

    fn push(&mut self, m: BlockMismatch) {
        self.total_mismatches += 1;
        if self.mismatches.len() < MAX_REPORTED {
            self.mismatches.push(m);
        }
    }
}

/// İki chunk'ı blok blok karşılaştırır (yerel koordinatlar üzerinden).
///
/// Farklı chunk pozisyonlarında olsa bile yerel içerik diff'lenir —
/// yakalama hatasını (yanlış chunk) da `pos_mismatch` ile bildirir.
pub fn diff_chunks(vanilla: &Chunk, ours: &Chunk) -> ChunkDiff {
    let mut diff = ChunkDiff::default();
    if vanilla.pos() != ours.pos() {
        // Pozisyon farklı: yine de içeriği karşılaştır, ama rapora ekle.
        diff.push(BlockMismatch {
            lx: 0,
            world_y: MIN_Y,
            lz: 0,
            vanilla: u16::MAX, // özel işaret: pos mismatch (raporda yorumlanır)
            ours: u16::MAX,
        });
    }
    for lz in 0..16usize {
        for lx in 0..16usize {
            for y in MIN_Y..MAX_Y {
                let a = vanilla.block(lx, y, lz);
                let b = ours.block(lx, y, lz);
                diff.compared += 1;
                if a != b {
                    diff.push(BlockMismatch {
                        lx,
                        world_y: y,
                        lz,
                        vanilla: a,
                        ours: b,
                    });
                }
            }
        }
    }
    diff
}

/// İnsan-okur rapor: ilk uyuşmazlıklar + toplam sayı.
pub fn diff_report(diff: &ChunkDiff) -> String {
    if diff.equal() {
        return format!("EŞLEŞME: {} blok karşılaştırıldı, fark yok", diff.compared);
    }
    let mut out = format!(
        "FARK: {} / {} blok uyuşmaz (ilk {} kayıt):",
        diff.total_mismatches,
        diff.compared,
        diff.mismatches.len()
    );
    for m in &diff.mismatches {
        if m.vanilla == u16::MAX && m.ours == u16::MAX {
            out.push_str("\n  ! chunk pozisyonları farklı");
        } else {
            out.push_str(&format!(
                "\n  ({}, {}, {}): vanilla={} ours={}",
                m.lx, m.world_y, m.lz, m.vanilla, m.ours
            ));
        }
    }
    if diff.total_mismatches > diff.mismatches.len() {
        out.push_str(&format!(
            "\n  ... ve {} kayıt daha",
            diff.total_mismatches - diff.mismatches.len()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::ChunkPos;

    fn filled_chunk(pos: ChunkPos, fill: u16) -> Chunk {
        let mut c = Chunk::new_air(pos);
        // Üst üste 8 blok dolu bir sütun + bir yüzey tabakası
        for y in 60..68 {
            for lz in 0..4 {
                for lx in 0..4 {
                    c.set_block(lx, y, lz, fill);
                }
            }
        }
        c
    }

    #[test]
    fn identical_chunks_equal() {
        let a = filled_chunk(ChunkPos::new(3, -7), 1);
        let b = filled_chunk(ChunkPos::new(3, -7), 1);
        let d = diff_chunks(&a, &b);
        assert!(d.equal(), "{}", diff_report(&d));
        assert_eq!(d.compared, 16 * 16 * (MAX_Y - MIN_Y) as usize);
    }

    #[test]
    fn single_block_diff_detected() {
        let a = filled_chunk(ChunkPos::new(0, 0), 1);
        let mut b = filled_chunk(ChunkPos::new(0, 0), 1);
        b.set_block(2, 64, 3, 0); // bir bloğu havaya çevir
        let d = diff_chunks(&a, &b);
        assert!(!d.equal());
        assert_eq!(d.total_mismatches, 1);
        let m = &d.mismatches[0];
        assert_eq!((m.lx, m.world_y, m.lz), (2, 64, 3));
        assert_eq!((m.vanilla, m.ours), (1, 0));
        let report = diff_report(&d);
        assert!(report.contains("(2, 64, 3)"), "{report}");
    }

    #[test]
    fn position_mismatch_flagged() {
        let a = filled_chunk(ChunkPos::new(0, 0), 1);
        let b = filled_chunk(ChunkPos::new(1, 0), 1);
        let d = diff_chunks(&a, &b);
        assert!(!d.equal());
        assert!(diff_report(&d).contains("pozisyon"));
    }

    #[test]
    fn report_capped_at_max_reported() {
        let a = Chunk::new_air(ChunkPos::new(0, 0));
        let mut b = Chunk::new_air(ChunkPos::new(0, 0));
        // 200 farklı blok yaz
        let mut n = 0;
        'outer: for y in 60..70 {
            for lz in 0..16 {
                for lx in 0..16 {
                    b.set_block(lx, y, lz, 1);
                    n += 1;
                    if n >= 200 {
                        break 'outer;
                    }
                }
            }
        }
        let d = diff_chunks(&a, &b);
        assert_eq!(d.total_mismatches, 200);
        assert_eq!(d.mismatches.len(), MAX_REPORTED);
        assert!(diff_report(&d).contains("ve 136 kayıt daha"));
    }

    #[test]
    fn empty_vs_air_chunk_equal() {
        let a = Chunk::new_air(ChunkPos::new(9, 9));
        let b = Chunk::new_air(ChunkPos::new(9, 9));
        assert!(diff_chunks(&a, &b).equal());
    }
}
