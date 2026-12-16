//! craftya-core: Craftya'nın temel veri yapıları.
//!
//! Bu crate Mojang kodunu KOPYALAMAZ. Clean-room kuralı için bkz. docs/CLEANROOM.md.
//! Buradaki tipler, herkese açık protokol dokümanlarından ve sunucu gözleminden
//! türetilmiş davranış paritesi içindir.

pub mod block;
pub mod chunk;
pub mod paletted;

pub use block::{BlockRegistry, BlockStateId};
pub use chunk::{Chunk, ChunkPos, Section, CHUNK_SIZE, MIN_Y, SECTIONS_PER_CHUNK};
pub use paletted::PalettedContainer;
