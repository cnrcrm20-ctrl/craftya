//! M7: Varlık (entity) durumu — spawn / move / despawn + kendi oyuncu senkronu.
//!
//! Temiz oda: alan sıraları herkese açık protokol dokümanlarından;
//! paket çözümleyiciler `craftya-protocol::play` içinde.

use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct EntityId(pub i32);

/// Varlık türü. Protokoldeki sayısal tip id'si korunur.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntityKind {
    Player,
    Other(u16),
}

/// 1.20.1 `minecraft:player` tip id'si — TODO(clean-room): canlı doğrula.
pub const ENTITY_TYPE_PLAYER: u16 = 120;

impl EntityKind {
    pub fn from_type_id(t: u16) -> Self {
        if t == ENTITY_TYPE_PLAYER {
            EntityKind::Player
        } else {
            EntityKind::Other(t)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Entity {
    pub id: EntityId,
    pub kind: EntityKind,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Önceki konum (interpolasyon için) — ilk spawn'da kendisiyle eşit.
    pub prev_x: f64,
    pub prev_y: f64,
    pub prev_z: f64,
    pub yaw: f32,
    pub pitch: f32,
    pub on_ground: bool,
    /// Hız (blok/saniye), Set Entity Motion'dan.
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
}

impl Entity {
    /// `alpha ∈ [0,1]` arası interpolasyon (önceki→şimdiki).
    pub fn lerped(&self, alpha: f64) -> (f64, f64, f64) {
        let a = alpha.clamp(0.0, 1.0);
        (
            self.prev_x + (self.x - self.prev_x) * a,
            self.prev_y + (self.y - self.prev_y) * a,
            self.prev_z + (self.z - self.prev_z) * a,
        )
    }
}

/// Tüm aktif varlıklar + kendi oyuncumuzun durumu.
#[derive(Debug, Default)]
pub struct EntityStore {
    entities: HashMap<EntityId, Entity>,
    /// Kendi oyuncumuzun varlık id'si (sunucu bize bildirir).
    pub self_id: Option<EntityId>,
    /// Son bekleyen senkron teleport id'si (Confirm ile kapatılır).
    pub pending_teleport: Option<i32>,
}

impl EntityStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn(&mut self, e: Entity) {
        self.entities.insert(e.id, e);
    }

    pub fn despawn(&mut self, id: EntityId) -> Option<Entity> {
        if self.self_id == Some(id) {
            self.self_id = None;
        }
        self.entities.remove(&id)
    }

    pub fn despawn_many(&mut self, ids: &[i32]) {
        for &i in ids {
            self.despawn(EntityId(i));
        }
    }

    pub fn get(&self, id: EntityId) -> Option<&Entity> {
        self.entities.get(&id)
    }

    pub fn len(&self) -> usize {
        self.entities.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Entity> {
        self.entities.values()
    }

    /// Göreli hareket (Update Entity Position): önceki konumu güncelle, delta uygula.
    pub fn move_by(&mut self, id: EntityId, dx: f64, dy: f64, dz: f64, yaw: f32, pitch: f32, on_ground: bool) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.prev_x = e.x;
            e.prev_y = e.y;
            e.prev_z = e.z;
            e.x += dx;
            e.y += dy;
            e.z += dz;
            e.yaw = yaw;
            e.pitch = pitch;
            e.on_ground = on_ground;
        }
    }

    /// Mutlak teleport (Teleport Entity / senkron).
    pub fn teleport(&mut self, id: EntityId, x: f64, y: f64, z: f64, yaw: f32, pitch: f32, on_ground: bool) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.prev_x = e.x;
            e.prev_y = e.y;
            e.prev_z = e.z;
            e.x = x;
            e.y = y;
            e.z = z;
            e.yaw = yaw;
            e.pitch = pitch;
            e.on_ground = on_ground;
        }
    }

    /// Kendi oyuncumuz için Synchronize Player Position — bekleyen teleport'u kaydeder.
    pub fn sync_self(&mut self, teleport_id: i32, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        self.pending_teleport = Some(teleport_id);
        if let Some(sid) = self.self_id {
            self.teleport(sid, x, y, z, yaw, pitch, true);
        }
    }

    /// Confirm Teleport — bekleyen teleport'u kapatır; bekleyen id uyuşmazsa false.
    pub fn confirm_teleport(&mut self, teleport_id: i32) -> bool {
        match self.pending_teleport.take() {
            Some(p) if p == teleport_id => true,
            other => {
                self.pending_teleport = other;
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: i32, x: f64, y: f64, z: f64) -> Entity {
        Entity {
            id: EntityId(id),
            kind: EntityKind::Player,
            x,
            y,
            z,
            prev_x: x,
            prev_y: y,
            prev_z: z,
            yaw: 0.0,
            pitch: 0.0,
            on_ground: true,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
        }
    }

    #[test]
    fn spawn_move_despawn() {
        let mut s = EntityStore::new();
        s.spawn(player(1, 0.0, 64.0, 0.0));
        assert_eq!(s.len(), 1);
        s.move_by(EntityId(1), 1.0, 0.0, -0.5, 90.0, 0.0, true);
        let e = s.get(EntityId(1)).unwrap();
        assert_eq!((e.x, e.y, e.z), (1.0, 64.0, -0.5));
        assert_eq!(e.yaw, 90.0);
        s.despawn_many(&[1]);
        assert!(s.is_empty());
    }

    #[test]
    fn lerp_between_prev_and_current() {
        let mut s = EntityStore::new();
        s.spawn(player(2, 0.0, 0.0, 0.0));
        s.move_by(EntityId(2), 10.0, 0.0, 0.0, 0.0, 0.0, true);
        let e = s.get(EntityId(2)).unwrap();
        let (x0, _, _) = e.lerped(0.0);
        let (x1, _, _) = e.lerped(1.0);
        let (xh, _, _) = e.lerped(0.5);
        assert_eq!(x0, 0.0);
        assert_eq!(x1, 10.0);
        assert_eq!(xh, 5.0);
    }

    #[test]
    fn self_sync_and_confirm() {
        let mut s = EntityStore::new();
        s.self_id = Some(EntityId(7));
        s.spawn(player(7, 1.0, 65.0, 1.0));
        s.sync_self(42, 5.0, 70.0, 5.0, 45.0, 10.0);
        assert_eq!(s.pending_teleport, Some(42));
        let e = s.get(EntityId(7)).unwrap();
        assert_eq!((e.x, e.y, e.z), (5.0, 70.0, 5.0));
        assert!(s.confirm_teleport(42));
        assert_eq!(s.pending_teleport, None);
        // Yanlış id reddedilir
        s.sync_self(43, 0.0, 0.0, 0.0, 0.0, 0.0);
        assert!(!s.confirm_teleport(99));
        assert_eq!(s.pending_teleport, Some(43));
    }

    #[test]
    fn kind_mapping() {
        assert_eq!(EntityKind::from_type_id(ENTITY_TYPE_PLAYER), EntityKind::Player);
        assert_eq!(EntityKind::from_type_id(5), EntityKind::Other(5));
    }

    #[test]
    fn despawn_clears_self_id() {
        let mut s = EntityStore::new();
        s.self_id = Some(EntityId(3));
        s.spawn(player(3, 0.0, 0.0, 0.0));
        s.despawn(EntityId(3));
        assert_eq!(s.self_id, None);
    }
}
