//! Uçuş kamerası: yaw/pitch, görünüm + projeksiyon matrisleri.

use glam::{Mat4, Vec3};

pub struct Camera {
    pub pos: Vec3,
    pub yaw: f32,   // radyan, 0 = +Z
    pub pitch: f32, // radyan, sıfır = düz bakan
    pub fov_deg: f32,
    pub near: f32,
    pub far: f32,
}

impl Camera {
    pub fn new(pos: Vec3) -> Self {
        Self {
            pos,
            yaw: 0.0,
            pitch: -0.3,
            fov_deg: 70.0,
            near: 0.1,
            far: 1024.0,
        }
    }

    /// Bakış yönü (normalize).
    pub fn forward(&self) -> Vec3 {
        Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.cos() * self.pitch.cos(),
        )
        .normalize()
    }

    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_to_rh(self.pos, self.forward(), Vec3::Y)
    }

    pub fn projection(&self, aspect: f32) -> Mat4 {
        // wgpu clip aralığı Z ∈ [0, 1] → perspective_rh (GL değil)
        Mat4::perspective_rh(self.fov_deg.to_radians(), aspect, self.near, self.far)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view_matrix()
    }

    /// Fare hareketi (delta piksel).
    pub fn rotate(&mut self, dx: f32, dy: f32) {
        const SENS: f32 = 0.0025;
        self.yaw += dx * SENS;
        self.pitch = (self.pitch - dy * SENS).clamp(-1.5533, 1.5533); // ±89°
    }

    pub fn move_forward(&mut self, dist: f32) {
        self.pos += self.forward() * dist;
    }

    pub fn move_strafe(&mut self, dist: f32) {
        let right = self.forward().cross(Vec3::Y).normalize_or_zero();
        self.pos += right * dist;
    }

    pub fn move_up(&mut self, dist: f32) {
        self.pos.y += dist;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_is_unit() {
        let mut c = Camera::new(Vec3::ZERO);
        c.yaw = 1.2;
        c.pitch = 0.5;
        assert!((c.forward().length() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn pitch_clamped() {
        let mut c = Camera::new(Vec3::ZERO);
        c.rotate(0.0, -100_000.0);
        assert!(c.pitch <= 1.5534);
        c.rotate(0.0, 100_000.0);
        assert!(c.pitch >= -1.5534);
    }

    #[test]
    fn view_proj_finite() {
        let c = Camera::new(Vec3::new(10.0, 70.0, -3.0));
        let m = c.view_proj(16.0 / 9.0);
        for col in m.to_cols_array() {
            assert!(col.is_finite());
        }
    }

    #[test]
    fn movement_moves_position() {
        let mut c = Camera::new(Vec3::ZERO);
        c.yaw = 0.0; // +Z'ye bak
        c.pitch = 0.0;
        c.move_forward(5.0);
        assert!(c.pos.z > 4.9, "ileri +Z olmalı: {:?}", c.pos);
        c.move_strafe(3.0);
        assert!(c.pos.x.abs() > 0.0 || c.pos.z > 4.9);
        c.move_up(2.0);
        assert!((c.pos.y - 2.0).abs() < 1e-5);
    }
}
