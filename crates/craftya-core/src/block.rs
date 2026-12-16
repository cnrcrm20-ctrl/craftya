//! Blok kayıt defteri (block registry).
//!
//! State ID'leri sunucudan/protokolden gelecek clean-room veriyle doldurulacak.
//! Aşağıdaki sayılar YER TUTUCUDUR (placeholder) — `reports/blocks.json` gibi
//! herkese açık veri raporlarından doğrulanacak.

use std::collections::HashMap;

/// Ağaç yapısındaki blok kimliği (registry index).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct BlockId(pub u16);

/// Protokolde/depoda kullanılan blok DURUM kimliği (block state id).
/// Vanilla'da bir bloğun birden fazla durumu olabilir (yön, açık/kapalı vs.).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct BlockStateId(pub u16);

pub const AIR_STATE: BlockStateId = BlockStateId(0);

#[derive(Clone, Debug)]
pub struct BlockDef {
    pub id: BlockId,
    pub name: &'static str,
    pub default_state: BlockStateId,
}

/// Oyunun bildiği blokların kayıt defteri.
#[derive(Clone, Debug, Default)]
pub struct BlockRegistry {
    by_name: HashMap<&'static str, BlockDef>,
    by_state: HashMap<BlockStateId, BlockId>,
}

impl BlockRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// İlk sürüm için iskelet kayıt. Tam liste protocol dump'ı ile gelecek.
    /// İsimler anvil/protokol formatına uygun namespaced (`minecraft:...`).
    pub fn skeleton() -> Self {
        let mut reg = Self::new();
        // TODO(clean-room): state id'leri herkese açık vanilla raporlarından doğrula.
        reg.register("minecraft:air", 0, 0);
        reg.register("minecraft:stone", 1, 1);
        reg.register("minecraft:granite", 2, 2);
        reg.register("minecraft:dirt", 4, 4);
        reg.register("minecraft:grass_block", 8, 8);
        reg.register("minecraft:cobblestone", 14, 14);
        reg.register("minecraft:bedrock", 33, 33);
        reg.register("minecraft:oak_planks", 15, 15);
        // TODO(clean-room): id'ler canlı vanilla dump'ıyla değiştirilecek.
        reg.register("minecraft:water", 9999, 9999);
        reg.register("minecraft:sand", 9998, 9998);
        reg.register("minecraft:oak_log", 9997, 9997);
        reg.register("minecraft:oak_leaves", 9996, 9996);
        reg.register("minecraft:crafting_table", 9995, 9995);
        reg.register("minecraft:glass", 9994, 9994);
        reg
    }

    pub fn register(&mut self, name: &'static str, id: u16, default_state: u16) {
        let def = BlockDef {
            id: BlockId(id),
            name,
            default_state: BlockStateId(default_state),
        };
        self.by_name.insert(name, def);
        self.by_state.insert(BlockStateId(default_state), BlockId(id));
    }

    pub fn by_name(&self, name: &str) -> Option<&BlockDef> {
        self.by_name.get(name)
    }

    pub fn block_of_state(&self, state: BlockStateId) -> Option<BlockId> {
        self.by_state.get(&state).copied()
    }

    /// State id'den blok adı ("minecraft:stone" gibi) — anvil yazımı için.
    pub fn name_of_state(&self, state: BlockStateId) -> Option<&'static str> {
        let id = self.block_of_state(state)?;
        self.by_name.values().find(|d| d.id == id).map(|d| d.name)
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeleton_registers_air_first() {
        let reg = BlockRegistry::skeleton();
        let air = reg.by_name("minecraft:air").expect("air kayıtlı olmalı");
        assert_eq!(air.default_state, AIR_STATE);
    }

    #[test]
    fn state_maps_back_to_block() {
        let reg = BlockRegistry::skeleton();
        let stone = reg.by_name("minecraft:stone").unwrap();
        assert_eq!(reg.block_of_state(stone.default_state), Some(stone.id));
        assert_eq!(reg.name_of_state(stone.default_state), Some("minecraft:stone"));
    }

    #[test]
    fn unknown_lookup_is_none() {
        let reg = BlockRegistry::skeleton();
        assert!(reg.by_name("minecraft:tnt").is_none());
    }
}
