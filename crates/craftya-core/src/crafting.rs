//! M6: Crafting — şekil eşleşmeli tarifler + vanilla'nın 2×2 çekirdek tarifleri.
//!
//! Item id'leri şimdilik blok state id'leri ile paylaşılıyor (ör. 15 = tahta
//! kalas); saf item'lar (çubuk) 0x1000+ bandında. Item registry M6b'de.

use crate::inventory::ItemStack;

/// Çubuk — blok değil, envanter öğesi.
pub const ITEM_STICK: u16 = 0x1001;
/// Kömür (ham) — envanter öğesi.
pub const ITEM_COAL: u16 = 0x1002;

/// Şekilli tarif. `pattern[r][c]`: `Some(item)` = o hücrede o öğe olmalı,
/// `None` = boş. Desenin dış çerçevesi boş satır/sütun içermez (normalize).
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub pattern: Vec<Vec<Option<u16>>>,
    pub result: ItemStack,
}

impl Recipe {
    fn rows(&self) -> usize {
        self.pattern.len()
    }

    fn cols(&self) -> usize {
        self.pattern.first().map(|r| r.len()).unwrap_or(0)
    }
}

/// Grid'i (boş satır/sütun atlanmış) sınırlayıcı kutusuna normalize eder.
fn normalize(grid: &[Vec<Option<ItemStack>>]) -> Option<Vec<Vec<Option<u16>>>> {
    let rows = grid.len();
    let cols = grid.first().map(|r| r.len()).unwrap_or(0);
    if rows == 0 || cols == 0 {
        return None;
    }
    let (mut min_r, mut max_r, mut min_c, mut max_c) = (usize::MAX, 0usize, usize::MAX, 0usize);
    let mut any = false;
    for (r, row) in grid.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            if cell.is_some() {
                any = true;
                min_r = min_r.min(r);
                max_r = max_r.max(r + 1);
                min_c = min_c.min(c);
                max_c = max_c.max(c + 1);
            }
        }
    }
    if !any {
        return None;
    }
    let mut out = Vec::with_capacity(max_r - min_r);
    for r in min_r..max_r {
        let mut row = Vec::with_capacity(max_c - min_c);
        for c in min_c..max_c {
            row.push(grid[r][c].map(|s| s.item));
        }
        out.push(row);
    }
    Some(out)
}

/// Grid ilk tarifle eşleşiyorsa sonucu döndürür.
pub fn find_recipe<'a>(
    grid: &[Vec<Option<ItemStack>>],
    recipes: &'a [Recipe],
) -> Option<&'a Recipe> {
    let norm = normalize(grid)?;
    recipes
        .iter()
        .find(|r| r.rows() == norm.len() && r.cols() == norm[0].len() && {
            // Desen kaydırmalı eşleşme yok: normalize edilmiş grid birebir eşleşmeli
            r.pattern.iter().zip(norm.iter()).all(|(pr, gr)| {
                pr.iter().zip(gr.iter()).all(|(p, g)| p == g)
            })
        })
}

/// Grid'deki her dolu hücreden 1 adet tüket (crafting çağrısından sonra).
pub fn consume_grid(grid: &mut [Vec<Option<ItemStack>>]) {
    for row in grid.iter_mut() {
        for cell in row.iter_mut() {
            if let Some(s) = cell.as_mut() {
                s.count -= 1;
                if s.count == 0 {
                    *cell = None;
                }
            }
        }
    }
}

/// Craft: eşleşen tarifin sonucunu döndürür, grid tüketilir.
pub fn craft(grid: &mut [Vec<Option<ItemStack>>], recipes: &[Recipe]) -> Option<ItemStack> {
    let result = find_recipe(grid, recipes)?.result;
    consume_grid(grid);
    Some(result)
}

#[cfg(test)]
fn stack(item: u16, count: u8) -> Option<ItemStack> {
    Some(ItemStack::new(item, count))
}

/// Vanilla'nın 2×2 çekirdek tarifleri (public bilgi):
/// - 1 kalas → 4 kalas herhangi bir odun türünden (burada meşe: 9997)
/// - 2 çubuk (dikey) → 4 çubuk
/// - 4 kalas (2×2) → tezgah
/// - 1 kömür + 1 çubuk (dikey) → 4 meşale (blok id 9994 meşale değil —
///   şimdilik sonuç item olarak duruyor; meşale bloğu M6b'de)
pub const STATE_OAK_LOG: u16 = 9997;
pub const STATE_PLANKS: u16 = 15;
pub const STATE_CRAFTING_TABLE: u16 = 9995;
pub const STATE_TORCH: u16 = 9994;

pub fn vanilla_recipes() -> Vec<Recipe> {
    vec![
        // 1 meşe kütüğü → 4 tahta kalas
        Recipe {
            pattern: vec![vec![Some(STATE_OAK_LOG)]],
            result: ItemStack::new(STATE_PLANKS, 4),
        },
        // 2 kalas (dikey) → 4 çubuk
        Recipe {
            pattern: vec![vec![Some(STATE_PLANKS)], vec![Some(STATE_PLANKS)]],
            result: ItemStack::new(ITEM_STICK, 4),
        },
        // 4 kalas (2×2) → tezgah
        Recipe {
            pattern: vec![
                vec![Some(STATE_PLANKS), Some(STATE_PLANKS)],
                vec![Some(STATE_PLANKS), Some(STATE_PLANKS)],
            ],
            result: ItemStack::new(STATE_CRAFTING_TABLE, 1),
        },
        // kömür + çubuk (dikey) → 4 meşale
        Recipe {
            pattern: vec![vec![Some(ITEM_COAL)], vec![Some(ITEM_STICK)]],
            result: ItemStack::new(STATE_TORCH, 4),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::STACK_MAX;

    fn empty_grid() -> Vec<Vec<Option<ItemStack>>> {
        vec![vec![None; 3]; 3]
    }

    #[test]
    fn planks_from_log() {
        let mut g = empty_grid();
        g[1][1] = stack(STATE_OAK_LOG, 3);
        let recipes = vanilla_recipes();
        let out = craft(&mut g, &recipes).unwrap();
        assert_eq!(out, ItemStack::new(STATE_PLANKS, 4));
        // tüketildi: kütük 3→2
        assert_eq!(g[1][1], stack(STATE_OAK_LOG, 2));
    }

    #[test]
    fn sticks_vertical_two_by_two_grid() {
        let mut g = vec![vec![None; 2]; 2];
        g[0][0] = stack(STATE_PLANKS, 1);
        g[1][0] = stack(STATE_PLANKS, 1);
        let out = craft(&mut g, &vanilla_recipes()).unwrap();
        assert_eq!(out, ItemStack::new(ITEM_STICK, 4));
        assert!(g.iter().all(|r| r.iter().all(|c| c.is_none())));
    }

    #[test]
    fn crafting_table_2x2_anywhere_in_3x3() {
        let mut g = empty_grid();
        g[0][0] = stack(STATE_PLANKS, 4);
        g[0][1] = stack(STATE_PLANKS, 4);
        g[1][0] = stack(STATE_PLANKS, 4);
        g[1][1] = stack(STATE_PLANKS, 4);
        let out = craft(&mut g, &vanilla_recipes()).unwrap();
        assert_eq!(out, ItemStack::new(STATE_CRAFTING_TABLE, 1));
    }

    #[test]
    fn horizontal_sticks_do_not_match() {
        let mut g = empty_grid();
        g[1][0] = stack(STATE_PLANKS, 1);
        g[1][1] = stack(STATE_PLANKS, 1);
        assert!(craft(&mut g, &vanilla_recipes()).is_none());
    }

    #[test]
    fn torch_recipe() {
        let mut g = empty_grid();
        g[0][2] = stack(ITEM_COAL, 1);
        g[1][2] = stack(ITEM_STICK, 1);
        let out = craft(&mut g, &vanilla_recipes()).unwrap();
        assert_eq!(out, ItemStack::new(STATE_TORCH, 4));
    }

    #[test]
    fn empty_grid_no_match() {
        let mut g = empty_grid();
        assert!(craft(&mut g, &vanilla_recipes()).is_none());
    }

    #[test]
    fn stack_max_clamps() {
        assert_eq!(ItemStack::new(1, 100).count, STACK_MAX);
    }
}
