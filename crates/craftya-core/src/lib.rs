//! craftya-core: Craftya'nın temel veri yapıları.
//!
//! Bu crate Mojang kodunu KOPYALAMAZ. Clean-room kuralı için bkz. docs/CLEANROOM.md.
//! Buradaki tipler, herkese açık protokol dokümanlarından ve sunucu gözleminden
//! türetilmiş davranış paritesi içindir.

pub mod anvil;
pub mod block;
pub mod chunk;
pub mod chunk_diff;
pub mod crafting;
pub mod entity;
pub mod inventory;
pub mod lod;
pub mod manager;
pub mod nbt;
pub mod paletted;
pub mod raycast;

pub use block::{BlockRegistry, BlockStateId};
pub use chunk::{
    Chunk, ChunkPos, Section, CHUNK_SIZE, MAX_Y, MIN_Y, SECTION_SIZE, SECTION_VOLUME,
    SECTIONS_PER_CHUNK,
};
pub use chunk_diff::{diff_chunks, diff_report, ChunkDiff};
pub use entity::{Entity, EntityId, EntityKind, EntityStore};
pub use lod::{lod_level_for_distance, LodLevel, FAR_DISTANCE_CHUNKS};
pub use manager::ChunkManager;
pub use paletted::PalettedContainer;
