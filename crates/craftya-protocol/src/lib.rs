//! Craftya protokol katmanı — vanilla Java protokolüyle BİREBİR uyum.
//!
//! Modüller:
//! - `varint`: protokolün temel sayı kodlaması
//! - `frame`: uzunluk önekli paket çerçeveleme + gövde okuyucu
//! - `status`: server list ping JSON çözümleyici
//! - `connection`: TCP handshake/status/login akışı
//!
//! Kullanım:
//! ```ignore
//! let mut conn = Connection::connect("127.0.0.1", 25565)?;
//! conn.handshake(767, "127.0.0.1", 25565, NEXT_STATUS)?;
//! conn.status_request()?;
//! let status = conn.read_status_response()?;
//! ```
//!
//! Kural: Hiçbir paket Mojang'dan kopyalanmaz. Paket ID'leri ve alan sırası
//! herkese açık protokol dokümanlarından + Craftya sunucusuna yapılan
//! clean-room gözlemden gelecek.
//!
//! Mimari: modlanabilir kalsın — paket işleyiciler trait tabanlı,
//! native mod sistemi (bkz. ROADMAP M10) üzerinden genişletilebilecek.

pub mod chunk_packet;
pub mod connection;
pub mod deflate;
pub mod frame;
pub mod play;
pub mod status;
pub mod varint;

pub use chunk_packet::parse_chunk_packet;
pub use connection::{Connection, LoginEvent};
pub use deflate::{inflate, zlib_compress, zlib_decompress};
pub use play::SyncPlayerPosition;
pub use status::{parse_status, StatusResponse};

/// Sunucudan gözlemlenecek protokol sürümü — 1.20.1 (763).
/// Kimlikler `play.rs` içinde resmî paket tablosuyla doğrulandı.
pub const PROTOCOL_VERSION: i32 = 763;

/// Varsayılan test sunucu adresi.
pub const CRAFTYA_HOST: &str = "craftya.aternos.me";
pub const DEFAULT_PORT: u16 = 25565;

/// Paket yönü.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Serverbound,
    Clientbound,
}

/// Paket kimliği: protokol sürümü + yön + id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PacketId {
    pub protocol: i32,
    pub direction: Direction,
    pub id: i32,
}

/// Paket çözümleyici trait — native modlar yeni paketler ekleyebilsin diye.
pub trait PacketHandler: Send + Sync {
    fn handles(&self) -> &[PacketId];
    fn handle(&mut self, id: PacketId, payload: &[u8]);
}

/// Paket kayıt defteri.
#[derive(Default)]
pub struct PacketRegistry {
    handlers: Vec<Box<dyn PacketHandler>>,
}

impl PacketRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, handler: Box<dyn PacketHandler>) {
        self.handlers.push(handler);
    }

    pub fn dispatch(&mut self, id: PacketId, payload: &[u8]) {
        for h in self.handlers.iter_mut() {
            if h.handles().contains(&id) {
                h.handle(id, payload);
            }
        }
    }

    pub fn handler_count(&self) -> usize {
        self.handlers.len()
    }
}

/// El sıkama (handshake) durumu — protokol sürümü buradan gelecek.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandshakeState {
    Start,
    Status,
    Login,
    Success,
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NullHandler;

    impl PacketHandler for NullHandler {
        fn handles(&self) -> &[PacketId] {
            &[]
        }
        fn handle(&mut self, _id: PacketId, _payload: &[u8]) {}
    }

    #[test]
    fn registry_accepts_handlers() {
        let mut reg = PacketRegistry::new();
        reg.register(Box::new(NullHandler));
        assert_eq!(reg.handler_count(), 1);
    }

    #[test]
    fn packet_id_equality() {
        let a = PacketId { protocol: 1, direction: Direction::Serverbound, id: 0 };
        let b = PacketId { protocol: 1, direction: Direction::Serverbound, id: 0 };
        assert_eq!(a, b);
    }

    #[test]
    fn craftya_host_is_aternos() {
        assert_eq!(CRAFTYA_HOST, "craftya.aternos.me");
    }
}
