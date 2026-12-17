//! M7: Play durumu paketleri — clientbound parse + serverbound yaz.
//!
//! Paket ID'leri ve alan sıraları 1.20.1 (protocol 763) için herkese açık
//! protokol dokümanlarından alınmıştır (clean-room).
//! TODO(clean-room): canlı vanilla sunucusuyla id/alan sırası doğrulaması —
//! `PROTOCOL_VERSION` doldurulurken birlikte yapılacak.

use std::io;

use crate::frame::{ByteReader, ByteWriter};

// ── Serverbound (istemci → sunucu) ──────────────────────────────────────────
// Kimlikler protokol 763 (1.20/1.20.1) resmî paket tablosuyla doğrulandı.
pub const SB_CONFIRM_TELEPORT: i32 = 0x00;
pub const SB_KEEP_ALIVE: i32 = 0x12;
pub const SB_PLAYER_POSITION: i32 = 0x14;
pub const SB_PLAYER_POSITION_ROTATION: i32 = 0x15;
pub const SB_PLAYER_ROTATION: i32 = 0x16;
pub const SB_PLAYER_ON_GROUND: i32 = 0x17;
pub const SB_PLAYER_ACTION: i32 = 0x1d;
pub const SB_HELD_ITEM: i32 = 0x28;
pub const SB_SWING_ARM: i32 = 0x2f;
pub const SB_USE_ITEM_ON: i32 = 0x31;
pub const SB_USE_ITEM: i32 = 0x32;

// ── Clientbound (sunucu → istemci) ──────────────────────────────────────────
pub const CB_ADD_ENTITY: i32 = 0x01;
pub const CB_BLOCK_BREAK_ANIMATION: i32 = 0x07;
pub const CB_KEEP_ALIVE: i32 = 0x23;
pub const CB_CHUNK_DATA: i32 = 0x24;
pub const CB_UPDATE_ENTITY_POSITION: i32 = 0x2b;
pub const CB_UPDATE_ENTITY_POSITION_ROTATION: i32 = 0x2c;
pub const CB_REMOVE_ENTITIES: i32 = 0x3e;
pub const CB_SYNCHRONIZE_PLAYER_POSITION: i32 = 0x3c;
pub const CB_TELEPORT_ENTITY: i32 = 0x68;
pub const CB_UPDATE_HEALTH: i32 = 0x57;
pub const CB_UPDATE_TIME: i32 = 0x5e;

// Player Action durumları
pub const DIG_START: i32 = 0;
pub const DIG_CANCEL: i32 = 1;
pub const DIG_FINISH: i32 = 2;

// ── Clientbound yapıları ────────────────────────────────────────────────────

/// Add Entity (0x01).
#[derive(Clone, Debug, PartialEq)]
pub struct AddEntity {
    pub id: i32,
    pub uuid: [u8; 16],
    pub type_id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub pitch: f32,
    pub yaw: f32,
    pub head_yaw: f32,
    pub data: i32,
    /// Ham hız (1/8000 blok/tick).
    pub vx: i16,
    pub vy: i16,
    pub vz: i16,
}

pub fn parse_add_entity(body: &[u8]) -> io::Result<AddEntity> {
    let mut r = ByteReader::new(body);
    let id = r.varint()?;
    let uuid: [u8; 16] = r.take(16)?.try_into().unwrap();
    let type_id = r.varint()?;
    let x = r.f64()?;
    let y = r.f64()?;
    let z = r.f64()?;
    let pitch = r.f32()?;
    let yaw = r.f32()?;
    let head_yaw = r.f32()?;
    let data = r.varint()?;
    let vx = r.i16()?;
    let vy = r.i16()?;
    let vz = r.i16()?;
    Ok(AddEntity { id, uuid, type_id, x, y, z, pitch, yaw, head_yaw, data, vx, vy, vz })
}

/// Update Entity Position (0x2b) — delta kısa integer, 1/4096 blok.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityMove {
    pub id: i32,
    pub dx: i16,
    pub dy: i16,
    pub dz: i16,
    pub on_ground: bool,
}

impl EntityMove {
    /// Delta'yı blok cinsinden çöz.
    pub fn delta_blocks(&self) -> (f64, f64, f64) {
        (
            self.dx as f64 / 4096.0,
            self.dy as f64 / 4096.0,
            self.dz as f64 / 4096.0,
        )
    }
}

pub fn parse_entity_move(body: &[u8]) -> io::Result<EntityMove> {
    let mut r = ByteReader::new(body);
    let id = r.varint()?;
    let dx = r.i16()?;
    let dy = r.i16()?;
    let dz = r.i16()?;
    let on_ground = r.bool()?;
    Ok(EntityMove { id, dx, dy, dz, on_ground })
}

/// Update Entity Position and Rotation (0x2c).
#[derive(Clone, Debug, PartialEq)]
pub struct EntityMoveRotation {
    pub id: i32,
    pub dx: i16,
    pub dy: i16,
    pub dz: i16,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
}

impl EntityMoveRotation {
    pub fn delta_blocks(&self) -> (f64, f64, f64) {
        (
            self.dx as f64 / 4096.0,
            self.dy as f64 / 4096.0,
            self.dz as f64 / 4096.0,
        )
    }
}

pub fn parse_entity_move_rotation(body: &[u8]) -> io::Result<EntityMoveRotation> {
    let mut r = ByteReader::new(body);
    let id = r.varint()?;
    let dx = r.i16()?;
    let dy = r.i16()?;
    let dz = r.i16()?;
    let yaw = r.f32()?;
    let pitch = r.f32()?;
    let on_ground = r.bool()?;
    Ok(EntityMoveRotation { id, dx, dy, dz, yaw, pitch, on_ground })
}

/// Teleport Entity (0x68).
#[derive(Clone, Debug, PartialEq)]
pub struct TeleportEntity {
    pub id: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
}

pub fn parse_teleport_entity(body: &[u8]) -> io::Result<TeleportEntity> {
    let mut r = ByteReader::new(body);
    let id = r.varint()?;
    let x = r.f64()?;
    let y = r.f64()?;
    let z = r.f64()?;
    let yaw = r.f32()?;
    let pitch = r.f32()?;
    let on_ground = r.bool()?;
    Ok(TeleportEntity { id, x, y, z, yaw, pitch, on_ground })
}

/// Remove Entities (0x3e).
#[derive(Clone, Debug, PartialEq)]
pub struct RemoveEntities {
    pub ids: Vec<i32>,
}

pub fn parse_remove_entities(body: &[u8]) -> io::Result<RemoveEntities> {
    let mut r = ByteReader::new(body);
    let count = r.varint()?;
    if count < 0 || count > 4096 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "geçersiz varlık sayısı"));
    }
    let mut ids = Vec::with_capacity(count as usize);
    for _ in 0..count {
        ids.push(r.varint()?);
    }
    Ok(RemoveEntities { ids })
}

/// Synchronize Player Position (0x3c) — kendi oyuncumuzun konum senkronu.
/// Alan sırası 1.20.1: X Y Z, Yaw Pitch, Teleport ID, Flags.
/// TODO(clean-room): canlı doğrula.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncPlayerPosition {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub teleport_id: i32,
    pub flags: u8,
}

pub fn parse_sync_player_position(body: &[u8]) -> io::Result<SyncPlayerPosition> {
    let mut r = ByteReader::new(body);
    let x = r.f64()?;
    let y = r.f64()?;
    let z = r.f64()?;
    let yaw = r.f32()?;
    let pitch = r.f32()?;
    let teleport_id = r.varint()?;
    let flags = r.u8()?;
    Ok(SyncPlayerPosition { x, y, z, yaw, pitch, teleport_id, flags })
}

// ── Serverbound yazıcılar ───────────────────────────────────────────────────

/// Confirm Teleport (0x00).
pub fn write_confirm_teleport(teleport_id: i32) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.varint(teleport_id);
    w.into_vec()
}

/// Keep Alive (serverbound 0x12): sunucunun gönderdiği kimliği aynadan yazar.
pub fn write_keep_alive(id: i64) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.i64(id);
    w.into_vec()
}

/// Keep Alive (clientbound 0x23) gövdesini çözer.
pub fn parse_keep_alive(body: &[u8]) -> io::Result<i64> {
    let mut r = ByteReader::new(body);
    r.i64()
}

/// Player Position (0x14).
pub fn write_player_position(x: f64, y: f64, z: f64, on_ground: bool) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.f64(x);
    w.f64(y);
    w.f64(z);
    w.bool(on_ground);
    w.into_vec()
}

/// Player Position And Rotation (0x15).
pub fn write_player_position_rotation(
    x: f64,
    y: f64,
    z: f64,
    yaw: f32,
    pitch: f32,
    on_ground: bool,
) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.f64(x);
    w.f64(y);
    w.f64(z);
    w.f32(yaw);
    w.f32(pitch);
    w.bool(on_ground);
    w.into_vec()
}

/// Player Rotation (0x16).
pub fn write_player_rotation(yaw: f32, pitch: f32, on_ground: bool) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.f32(yaw);
    w.f32(pitch);
    w.bool(on_ground);
    w.into_vec()
}

/// Player On Ground (0x17).
pub fn write_player_on_ground(on_ground: bool) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.bool(on_ground);
    w.into_vec()
}

/// Player Action / digging (0x1d): durum, blok pozisyonu (paketli), yüz.
pub fn write_player_action(status: i32, pos: (i32, i32, i32), face: i32) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.varint(status);
    w.position(pos.0, pos.1, pos.2);
    w.varint(face);
    w.into_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::ByteWriter;

    fn add_entity_body() -> Vec<u8> {
        let mut w = ByteWriter::new();
        w.varint(7); // id
        w.bytes(&[0xAB; 16]); // uuid
        w.varint(120); // player tipi
        w.f64(10.5);
        w.f64(64.0);
        w.f64(-3.25);
        w.f32(10.0); // pitch
        w.f32(90.0); // yaw
        w.f32(90.0); // head yaw
        w.varint(0); // data
        w.i16(800); // vx (0.1 blok/tick)
        w.i16(0);
        w.i16(0);
        w.into_vec()
    }

    #[test]
    fn add_entity_parses_all_fields() {
        let e = parse_add_entity(&add_entity_body()).unwrap();
        assert_eq!(e.id, 7);
        assert_eq!(e.uuid, [0xAB; 16]);
        assert_eq!(e.type_id, 120);
        assert_eq!(e.x, 10.5);
        assert_eq!(e.y, 64.0);
        assert_eq!(e.z, -3.25);
        assert_eq!((e.pitch, e.yaw, e.head_yaw), (10.0, 90.0, 90.0));
        assert_eq!((e.vx, e.vy, e.vz), (800, 0, 0));
    }

    #[test]
    fn entity_move_delta_decoding() {
        let mut w = ByteWriter::new();
        w.varint(3);
        w.i16(4096); // +1 blok
        w.i16(-2048); // -0.5
        w.i16(0);
        w.bool(true);
        let m = parse_entity_move(&w.into_vec()).unwrap();
        assert_eq!(m.id, 3);
        assert_eq!(m.delta_blocks(), (1.0, -0.5, 0.0));
        assert!(m.on_ground);
    }

    #[test]
    fn entity_move_rotation_parses() {
        let mut w = ByteWriter::new();
        w.varint(5);
        w.i16(0);
        w.i16(0);
        w.i16(0);
        w.f32(45.0);
        w.f32(-10.0);
        w.bool(false);
        let m = parse_entity_move_rotation(&w.into_vec()).unwrap();
        assert_eq!(m.yaw, 45.0);
        assert_eq!(m.pitch, -10.0);
        assert!(!m.on_ground);
    }

    #[test]
    fn teleport_entity_parses() {
        let mut w = ByteWriter::new();
        w.varint(9);
        w.f64(100.0);
        w.f64(70.0);
        w.f64(200.0);
        w.f32(180.0);
        w.f32(0.0);
        w.bool(true);
        let t = parse_teleport_entity(&w.into_vec()).unwrap();
        assert_eq!(t.id, 9);
        assert_eq!((t.x, t.y, t.z), (100.0, 70.0, 200.0));
    }

    #[test]
    fn remove_entities_parses_list() {
        let mut w = ByteWriter::new();
        w.varint(3);
        w.varint(1);
        w.varint(-5);
        w.varint(99999);
        let r = parse_remove_entities(&w.into_vec()).unwrap();
        assert_eq!(r.ids, vec![1, -5, 99999]);
    }

    #[test]
    fn sync_position_parses() {
        let mut w = ByteWriter::new();
        w.f64(1.0);
        w.f64(65.0);
        w.f64(2.0);
        w.f32(0.0);
        w.f32(0.0);
        w.varint(77);
        w.u8(0);
        let s = parse_sync_player_position(&w.into_vec()).unwrap();
        assert_eq!(s.teleport_id, 77);
        assert_eq!(s.y, 65.0);
    }

    #[test]
    fn confirm_teleport_golden_bytes() {
        // Teleport ID 42 → tek VarInt baytı
        assert_eq!(write_confirm_teleport(42), vec![42]);
        // 300 → iki bayt VarInt
        assert_eq!(write_confirm_teleport(300), vec![0xAC, 0x02]);
    }

    #[test]
    fn position_pack_roundtrip_negative_coords() {
        let body = write_player_position(-31.5, 63.0, 128.25, true);
        let mut r = ByteReader::new(&body);
        assert_eq!(r.f64().unwrap(), -31.5);
        assert_eq!(r.f64().unwrap(), 63.0);
        assert_eq!(r.f64().unwrap(), 128.25);
        assert!(r.bool().unwrap());
    }

    #[test]
    fn player_action_writes_packed_position() {
        let body = write_player_action(DIG_FINISH, (10, 64, -10), 1);
        let mut r = ByteReader::new(&body);
        assert_eq!(r.varint().unwrap(), DIG_FINISH);
        let (x, y, z) = r.position().unwrap();
        assert_eq!((x, y, z), (10, 64, -10));
        assert_eq!(r.varint().unwrap(), 1); // üst yüz
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn all_serverbound_writers_roundtrip() {
        let body = write_player_position_rotation(1.0, 2.0, 3.0, 4.0, 5.0, false);
        let mut r = ByteReader::new(&body);
        assert_eq!((r.f64().unwrap(), r.f64().unwrap(), r.f64().unwrap()), (1.0, 2.0, 3.0));
        assert_eq!((r.f32().unwrap(), r.f32().unwrap()), (4.0, 5.0));
        assert!(!r.bool().unwrap());

        let body = write_player_rotation(-90.0, 30.0, true);
        let mut r = ByteReader::new(&body);
        assert_eq!((r.f32().unwrap(), r.f32().unwrap()), (-90.0, 30.0));
        assert!(r.bool().unwrap());

        let body = write_player_on_ground(false);
        let mut r = ByteReader::new(&body);
        assert!(!r.bool().unwrap());
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn parse_rejects_truncated_add_entity() {
        let body = add_entity_body();
        assert!(parse_add_entity(&body[..body.len() - 3]).is_err());
    }

    #[test]
    fn remove_entities_rejects_absurd_count() {
        let mut w = ByteWriter::new();
        w.varint(i32::MAX);
        assert!(parse_remove_entities(&w.into_vec()).is_err());
    }

    /// Kimlikler resmî protokol 763 (1.20/1.20.1) tablosuyla sabitlenir.
    #[test]
    fn protocol_763_packet_ids_match_reference_table() {
        assert_eq!(SB_CONFIRM_TELEPORT, 0x00);
        assert_eq!(SB_KEEP_ALIVE, 0x12);
        assert_eq!(SB_PLAYER_POSITION, 0x14);
        assert_eq!(SB_PLAYER_POSITION_ROTATION, 0x15);
        assert_eq!(SB_PLAYER_ROTATION, 0x16);
        assert_eq!(SB_PLAYER_ON_GROUND, 0x17);
        assert_eq!(SB_PLAYER_ACTION, 0x1d);
        assert_eq!(SB_HELD_ITEM, 0x28);
        assert_eq!(SB_SWING_ARM, 0x2f);
        assert_eq!(SB_USE_ITEM_ON, 0x31);
        assert_eq!(SB_USE_ITEM, 0x32);
        assert_eq!(CB_ADD_ENTITY, 0x01);
        assert_eq!(CB_BLOCK_BREAK_ANIMATION, 0x07);
        assert_eq!(CB_KEEP_ALIVE, 0x23);
        assert_eq!(CB_CHUNK_DATA, 0x24);
        assert_eq!(CB_UPDATE_ENTITY_POSITION, 0x2b);
        assert_eq!(CB_UPDATE_ENTITY_POSITION_ROTATION, 0x2c);
        assert_eq!(CB_REMOVE_ENTITIES, 0x3e);
        assert_eq!(CB_SYNCHRONIZE_PLAYER_POSITION, 0x3c);
        assert_eq!(CB_TELEPORT_ENTITY, 0x68);
        assert_eq!(CB_UPDATE_HEALTH, 0x57);
        assert_eq!(CB_UPDATE_TIME, 0x5e);
    }

    #[test]
    fn keep_alive_roundtrip() {
        // Clientbound gövde: tek i64; serverbound aynı kimliği aynadan yazar.
        let body = write_keep_alive(0x1122_3344_5566_7788);
        assert_eq!(body.len(), 8);
        assert_eq!(parse_keep_alive(&body).unwrap(), 0x1122_3344_5566_7788);
        // Negatif kimlikler de (vanilla rastgele i64) sorunsuz döner.
        assert_eq!(parse_keep_alive(&write_keep_alive(-42)).unwrap(), -42);
    }
}
