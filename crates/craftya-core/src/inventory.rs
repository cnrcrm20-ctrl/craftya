//! M6: Envanter — 36 slot (9 hotbar + 27 ana), yığın birleştirme kuralları.

/// Varsayılan yığın üst sınırı (vanilla: 64).
pub const STACK_MAX: u8 = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ItemStack {
    /// Öğe id'si (şimdilik blok state id'leri; item registry M6b'de).
    pub item: u16,
    pub count: u8,
}

impl ItemStack {
    pub fn new(item: u16, count: u8) -> Self {
        Self { item, count: count.min(STACK_MAX) }
    }
}

/// 36 slotlu envanter. Slot 0..9 = hotbar (seçili), 9..36 = ana bölüm.
#[derive(Clone, Debug)]
pub struct Inventory {
    pub slots: Vec<Option<ItemStack>>,
    /// Seçili hotbar slotu (0..9).
    pub selected: usize,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::new()
    }
}

impl Inventory {
    pub fn new() -> Self {
        Self {
            slots: vec![None; 36],
            selected: 0,
        }
    }

    pub fn selected_stack(&self) -> Option<ItemStack> {
        self.slots.get(self.selected).copied().flatten()
    }

    pub fn select(&mut self, slot: usize) {
        if slot < 9 {
            self.selected = slot;
        }
    }

    /// Hotbar'da ileri/geri sarma (tekerlek).
    pub fn cycle_selected(&mut self, delta: i32) {
        let cur = self.selected as i32;
        let next = (cur + delta).rem_euclid(9);
        self.selected = next as usize;
    }

    /// Ekle: önce mevcut yığınları tamamla (ana bölüm → hotbar), sonra boş slot.
    /// Kalanı döndürür (hiç sığmazsa count aynen geri).
    pub fn add(&mut self, item: u16, count: u8) -> u8 {
        let mut remaining = count;
        if remaining == 0 {
            return 0;
        }
        // 1) Aynı itemli yığınları tamamla:9..36 sonra 0..9
        for range in [9..36, 0..9] {
            for i in range {
                if remaining == 0 {
                    return 0;
                }
                if let Some(s) = self.slots[i] {
                    if s.item == item && s.count < STACK_MAX {
                        let space = STACK_MAX - s.count;
                        let take = remaining.min(space);
                        self.slots[i] = Some(ItemStack { item, count: s.count + take });
                        remaining -= take;
                    }
                }
            }
        }
        // 2) Boş slotlar
        for range in [9..36, 0..9] {
            for i in range {
                if remaining == 0 {
                    return 0;
                }
                if self.slots[i].is_none() {
                    let take = remaining.min(STACK_MAX);
                    self.slots[i] = Some(ItemStack { item, count: take });
                    remaining -= take;
                }
            }
        }
        remaining
    }

    /// Seçili stack'ten `count` kadar tüket; stack biterse slotu boşalt.
    pub fn consume_selected(&mut self, count: u8) -> u8 {
        let Some(s) = self.selected_stack() else {
            return 0;
        };
        let take = count.min(s.count);
        let left = s.count - take;
        self.slots[self.selected] = if left == 0 {
            None
        } else {
            Some(ItemStack { item: s.item, count: left })
        };
        take
    }

    /// Seçili stack'i tamamen al (blok yerleştirme için) ve slotu boşalt.
    pub fn take_selected(&mut self) -> Option<ItemStack> {
        let s = self.selected_stack()?;
        self.slots[self.selected] = None;
        Some(s)
    }

    /// Yerleştirme sonrası artanı geri koy (tamamen tükenmediyse).
    pub fn return_selected(&mut self, stack: ItemStack) {
        if stack.count == 0 {
            return;
        }
        if self.slots[self.selected].is_none() {
            self.slots[self.selected] = Some(stack);
        } else {
            let left = self.add(stack.item, stack.count);
            debug_assert_eq!(left, 0, "geri koyma taşmamalı");
        }
    }

    /// Toplam adet (tüm slotlar).
    pub fn count_of(&self, item: u16) -> u32 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.item == item)
            .map(|s| s.count as u32)
            .sum()
    }

    /// İki slotu değiştir.
    pub fn swap(&mut self, a: usize, b: usize) {
        if a < 36 && b < 36 {
            self.slots.swap(a, b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_fills_then_overflows_to_new_slot() {
        let mut inv = Inventory::new();
        let left = inv.add(1, 100); // 64 + 36
        assert_eq!(left, 0);
        assert_eq!(inv.slots[9], Some(ItemStack::new(1, 64)));
        assert_eq!(inv.slots[10], Some(ItemStack::new(1, 36)));
        assert_eq!(inv.count_of(1), 100);
    }

    #[test]
    fn add_merges_partial_stack_first() {
        let mut inv = Inventory::new();
        inv.slots[9] = Some(ItemStack::new(5, 60));
        inv.add(5, 10);
        assert_eq!(inv.slots[9], Some(ItemStack::new(5, 64)));
        assert_eq!(inv.slots[10], Some(ItemStack::new(5, 6)));
    }

    #[test]
    fn add_returns_leftover_when_full() {
        let mut inv = Inventory::new();
        for i in 0..36 {
            inv.slots[i] = Some(ItemStack::new(7, 64));
        }
        assert_eq!(inv.add(7, 3), 3);
    }

    #[test]
    fn consume_selected_decrements_and_clears() {
        let mut inv = Inventory::new();
        inv.slots[0] = Some(ItemStack::new(1, 2));
        assert_eq!(inv.consume_selected(1), 1);
        assert_eq!(inv.selected_stack(), Some(ItemStack::new(1, 1)));
        assert_eq!(inv.consume_selected(5), 1);
        assert_eq!(inv.selected_stack(), None);
    }

    #[test]
    fn take_and_return_selected() {
        let mut inv = Inventory::new();
        inv.slots[3] = Some(ItemStack::new(4, 64));
        inv.select(3);
        let s = inv.take_selected().unwrap();
        assert_eq!(s.count, 64);
        assert_eq!(inv.selected_stack(), None);
        inv.return_selected(ItemStack::new(4, 63));
        assert_eq!(inv.selected_stack(), Some(ItemStack::new(4, 63)));
    }

    #[test]
    fn cycle_hotbar_wraps() {
        let mut inv = Inventory::new();
        inv.select(0);
        inv.cycle_selected(-1);
        assert_eq!(inv.selected, 8);
        inv.cycle_selected(2);
        assert_eq!(inv.selected, 1);
        // 9 dışı seçim reddedilir
        inv.select(9);
        assert_eq!(inv.selected, 1);
    }

    #[test]
    fn swap_slots() {
        let mut inv = Inventory::new();
        inv.slots[0] = Some(ItemStack::new(1, 5));
        inv.slots[9] = Some(ItemStack::new(2, 7));
        inv.swap(0, 9);
        assert_eq!(inv.slots[0], Some(ItemStack::new(2, 7)));
        assert_eq!(inv.slots[9], Some(ItemStack::new(1, 5)));
    }
}
