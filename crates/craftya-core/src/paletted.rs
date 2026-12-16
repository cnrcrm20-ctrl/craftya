//! Vanilla ağ biçimiyle uyumlu paletli blok deposu (PalettedContainer).
//!
//! Davranış, herkese açık protokol dokümanlarından bilinen kurallara göre:
//! - Değerler 64 bit'lik long'lara paketlenir, long sınırlarını ASLA aşmaz
//!   (spanning yok).
//! - Blok paleti minimum 4 bit ile başlar, 8 bit'i aşınca doğrudan global
//!   palette (doğrudan state id) geçer.
//! - Palet 1 elemanlıysa bits = 0, data dizisi boştur.

/// Ağ biçiminde global palette için bit genişliği (state id 0..65535).
const GLOBAL_BITS: u8 = 16;

fn longs_for(len: usize, bits: u8) -> usize {
    if bits == 0 || len == 0 {
        return 0;
    }
    let per_long = (64 / bits as usize).max(1);
    len.div_ceil(per_long)
}

fn write_at(data: &mut [u64], idx: usize, bits: u8, value: u16) {
    debug_assert!(bits > 0);
    let per_long = (64 / bits as usize).max(1);
    let long_idx = idx / per_long;
    let offset = (idx % per_long) * bits as usize;
    let mask = (1u64 << bits) - 1;
    let long = &mut data[long_idx];
    *long = (*long & !(mask << offset)) | (((value as u64) & mask) << offset);
}

/// Ham long dizisinden tek indeksli değeri okur (spanning'siz paketleme).
/// Ağ/çözümleme katmanları için halka açık yardımcı.
pub fn unpack_entry(data: &[u64], idx: usize, bits: u8) -> u16 {
    debug_assert!(bits > 0);
    read_at(data, idx, bits)
}

fn read_at(data: &[u64], idx: usize, bits: u8) -> u16 {
    debug_assert!(bits > 0);
    let per_long = (64 / bits as usize).max(1);
    let long_idx = idx / per_long;
    let offset = (idx % per_long) * bits as usize;
    let mask = (1u64 << bits) - 1;
    ((data[long_idx] >> offset) & mask) as u16
}

/// Paletli, bit-paketlemeli dizin -> blok state deposu.
///
/// `len` boyutu sabittir (bir section için 4096).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PalettedContainer {
    len: usize,
    bits: u8,
    global: bool,
    /// Global modda boştur; normal modda state id paleti.
    palette: Vec<u16>,
    data: Vec<u64>,
    min_bits: u8,
    max_bits: u8,
}

impl PalettedContainer {
    /// Tek değerli (bits = 0) yeni kap. İçerik `state` ile doludur.
    pub fn single(state: u16, len: usize, min_bits: u8, max_bits: u8) -> Self {
        assert!(min_bits <= max_bits && max_bits <= GLOBAL_BITS);
        Self {
            len,
            bits: 0,
            global: false,
            palette: vec![state],
            data: Vec::new(),
            min_bits,
            max_bits,
        }
    }

    /// Blok section'ı için standart kap (min 4 bit, max 8 bit).
    pub fn blocks(state: u16, len: usize) -> Self {
        Self::single(state, len, 4, 8)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn bits(&self) -> u8 {
        self.bits
    }

    pub fn is_global(&self) -> bool {
        self.global
    }

    pub fn palette(&self) -> &[u16] {
        &self.palette
    }

    pub fn get(&self, idx: usize) -> u16 {
        assert!(idx < self.len, "index {idx} >= {}", self.len);
        if self.global {
            read_at(&self.data, idx, GLOBAL_BITS)
        } else if self.bits == 0 {
            self.palette[0]
        } else {
            let p = read_at(&self.data, idx, self.bits) as usize;
            self.palette[p]
        }
    }

    pub fn set(&mut self, idx: usize, state: u16) {
        assert!(idx < self.len, "index {idx} >= {}", self.len);
        if self.global {
            write_at(&mut self.data, idx, GLOBAL_BITS, state);
            return;
        }
        if let Some(pos) = self.palette.iter().position(|&s| s == state) {
            if self.bits == 0 {
                // Tek değerli kap: zaten doğru değer, hiçbir şey yazmaya gerek yok.
                debug_assert_eq!(pos, 0);
                return;
            }
            write_at(&mut self.data, idx, self.bits, pos as u16);
            return;
        }

        // Yeni state: palet yer tutuyorsa sadece ekle, yoksa büyüt/global'e geç.
        let capacity = 1usize << self.bits; // bits=0 iken kapasite 1
        if self.palette.len() < capacity {
            self.palette.push(state);
            write_at(&mut self.data, idx, self.bits, (self.palette.len() - 1) as u16);
            return;
        }

        let values: Vec<u16> = (0..self.len).map(|i| self.get(i)).collect();
        if self.bits < self.max_bits {
            let new_bits = self.bits.max(self.min_bits).max(self.bits + 1);
            self.rebuild(new_bits, self.palette.clone(), &values, idx, state, false);
        } else {
            // Global palette'e geç (doğrudan state id'ler).
            self.rebuild(GLOBAL_BITS, Vec::new(), &values, idx, state, true);
        }
    }

    /// Tüm değerleri okuyup yeni bit genişliği/paletle yeniden paketler,
    /// ardından `idx`'ye `state` yazar.
    fn rebuild(
        &mut self,
        new_bits: u8,
        new_palette: Vec<u16>,
        values: &[u16],
        idx: usize,
        state: u16,
        global: bool,
    ) {
        let mut new_data = vec![0u64; longs_for(self.len, new_bits)];
        if global {
            for (i, &v) in values.iter().enumerate() {
                write_at(&mut new_data, i, new_bits, v);
            }
            write_at(&mut new_data, idx, new_bits, state);
            self.palette = Vec::new();
        } else {
            let mut palette = new_palette;
            if !palette.contains(&state) {
                palette.push(state);
            }
            for (i, &v) in values.iter().enumerate() {
                let pos = palette
                    .iter()
                    .position(|&p| p == v)
                    .expect("rebuild: eski değer yeni palettede olmalı");
                write_at(&mut new_data, i, new_bits, pos as u16);
            }
            let pos = palette.iter().position(|&p| p == state).unwrap();
            write_at(&mut new_data, idx, new_bits, pos as u16);
            self.palette = palette;
        }
        self.bits = new_bits;
        self.global = global;
        self.data = new_data;
    }

    /// Anvil (disk) yazımı için: (palet, opsiyonel data).
    ///
    /// Kurallar (herkese açık chunk formatı):
    /// - Palet = ilk görülme sırasına göre benzersiz state'ler.
    /// - Tek benzersiz value varsa `data` YOKTUR (tek değerli bölüm).
    /// - bits = max(4, ceil(log2(palet_uzunluğu))), spanning'siz paketleme.
    pub fn to_palette_data(&self) -> (Vec<u16>, Option<Vec<u64>>) {
        let mut palette: Vec<u16> = Vec::new();
        let mut values: Vec<u16> = Vec::with_capacity(self.len);
        for i in 0..self.len {
            let v = self.get(i);
            values.push(v);
            if !palette.contains(&v) {
                palette.push(v);
            }
        }
        if palette.len() <= 1 {
            return (palette, None);
        }
        // ceil(log2(len)) = bits(len-1); sonra min 4.
        let bits = ((usize::BITS - (palette.len() - 1).leading_zeros()) as u8).max(4);
        let per_long = 64 / bits as usize;
        let mut data = vec![0u64; values.len().div_ceil(per_long)];
        let mask = (1u64 << bits) - 1;
        for (i, &v) in values.iter().enumerate() {
            let pos = palette.iter().position(|&p| p == v).unwrap() as u64;
            let long_idx = i / per_long;
            let offset = (i % per_long) * bits as usize;
            data[long_idx] |= (pos & mask) << offset;
        }
        (palette, Some(data))
    }

    /// Ağ (network) biçimi: (bits, palet, long dizisi).
    pub fn to_network(&self) -> (u8, Vec<u16>, Vec<u64>) {
        if self.global {
            (GLOBAL_BITS, Vec::new(), self.data.clone())
        } else if self.bits == 0 {
            (0, self.palette.clone(), Vec::new())
        } else {
            (self.bits, self.palette.clone(), self.data.clone())
        }
    }

    /// Ağ biçiminden yeniden kur. `palette` boşsa global mod.
    pub fn from_network(
        bits: u8,
        palette: Vec<u16>,
        data: Vec<u64>,
        len: usize,
        min_bits: u8,
        max_bits: u8,
    ) -> Self {
        let global = palette.is_empty();
        if !global && bits > 0 {
            assert!(bits >= min_bits, "bits min_bits'ten küçük olamaz");
        }
        if bits > 0 {
            assert_eq!(data.len(), longs_for(len, bits), "long sayısı yanlış");
        }
        if global {
            assert_eq!(bits, GLOBAL_BITS);
        } else if bits > 0 {
            assert!(palette.len() <= (1usize << bits));
        }
        Self {
            len,
            bits,
            global,
            palette,
            data,
            min_bits,
            max_bits,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTION_LEN: usize = 4096;

    #[test]
    fn single_value_container_reads_everywhere() {
        let c = PalettedContainer::blocks(0, SECTION_LEN);
        assert_eq!(c.bits(), 0);
        assert_eq!(c.get(0), 0);
        assert_eq!(c.get(4095), 0);
    }

    #[test]
    fn set_get_roundtrip_simple() {
        let mut c = PalettedContainer::blocks(0, SECTION_LEN);
        c.set(0, 1);
        c.set(4095, 1);
        c.set(100, 7);
        assert_eq!(c.get(0), 1);
        assert_eq!(c.get(4095), 1);
        assert_eq!(c.get(100), 7);
        assert_eq!(c.get(101), 0);
        assert!(c.bits() >= 4);
    }

    #[test]
    fn palette_grows_and_preserves_values() {
        let mut c = PalettedContainer::blocks(0, SECTION_LEN);
        // 300 farklı state: 8 bit (256 kapasite) sınırını aşacak → global'e geçiş.
        for i in 0..SECTION_LEN {
            c.set(i, (i % 300) as u16);
        }
        for i in 0..SECTION_LEN {
            assert_eq!(c.get(i), (i % 300) as u16, "idx {i}");
        }
        assert!(c.is_global(), "8 bit aşınca global palette'e geçmeli");
    }

    #[test]
    fn no_spanning_across_longs() {
        // 5 bit → long başına 12 entry (64/5 = 12, spanning yok).
        let mut c = PalettedContainer::single(0, SECTION_LEN, 5, 8);
        // Palet dolana kadar 5 bit'te tut, sonra da yazmaya devam et.
        for i in 0..32 {
            c.set(i, (i % 16) as u16 + 1);
        }
        let (bits, _, data) = c.to_network();
        let per_long = 64 / bits as usize;
        assert_eq!(data.len(), SECTION_LEN.div_ceil(per_long));
        // Uzunluk hesabı spanning'siz formüle göre: 4096 / 12 = 341.33 → 342
        if bits == 5 {
            assert_eq!(data.len(), 342);
        }
    }

    #[test]
    fn network_roundtrip_preserves_all() {
        let mut c = PalettedContainer::blocks(0, SECTION_LEN);
        for i in 0..SECTION_LEN {
            c.set(i, (i % 50) as u16);
        }
        let (bits, palette, data) = c.to_network();
        let c2 = PalettedContainer::from_network(
            bits,
            palette,
            data,
            SECTION_LEN,
            4,
            8,
        );
        for i in (0..SECTION_LEN).step_by(37) {
            assert_eq!(c.get(i), c2.get(i), "idx {i}");
        }
        assert_eq!(c2.bits(), c.bits());
        assert_eq!(c2.is_global(), c.is_global());
    }

    #[test]
    #[should_panic]
    fn out_of_bounds_panics() {
        let c = PalettedContainer::blocks(0, SECTION_LEN);
        c.get(SECTION_LEN);
    }

    #[test]
    fn data_long_count_for_4_bits() {
        // 4 bit → long başına 16 entry → 4096/16 = 256 long.
        let mut c = PalettedContainer::blocks(0, SECTION_LEN);
        c.set(0, 1);
        let (_, _, data) = c.to_network();
        assert_eq!(data.len(), 256);
    }
}
