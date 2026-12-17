//! Seed'li Perlin gradient noise + fBm.
//!
//! Sıfırdan yazıldı (clean-room). Vanilla paritesi (M4b) için vanilla'nın
//! gürültü algoritmaları birebir uygulanacak — bu modül temel altyapı.

/// SplitMix64 — deterministik tohum dağıtıcı.
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_f64(&mut self) -> f64 {
        // [0, 1)
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

const GRAD: [[f64; 2]; 8] = [
    [1.0, 1.0],
    [-1.0, 1.0],
    [1.0, -1.0],
    [-1.0, -1.0],
    [1.0, 0.0],
    [-1.0, 0.0],
    [0.0, 1.0],
    [0.0, -1.0],
];

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// 2B Perlin noise; çıktı yaklaşık [-1, 1].
pub struct Perlin2 {
    perm: [u8; 512],
}

impl Perlin2 {
    pub fn new(seed: u64) -> Self {
        let mut rng = SplitMix64::new(seed);
        let mut p = [0u8; 256];
        for (i, v) in p.iter_mut().enumerate() {
            *v = i as u8;
        }
        // Fisher-Yates
        for i in (1..256).rev() {
            let j = rng.next_u64() as usize % (i + 1);
            p.swap(i, j);
        }
        let mut perm = [0u8; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
        }
        Self { perm }
    }

    fn grad(&self, hash: u8, x: f64, y: f64) -> f64 {
        let g = GRAD[(hash & 7) as usize];
        g[0] * x + g[1] * y
    }

    /// Perlin noise, yaklaşık [-1, 1].
    pub fn noise(&self, x: f64, y: f64) -> f64 {
        let xi = x.floor() as i64;
        let yi = y.floor() as i64;
        let xf = x - xi as f64;
        let yf = y - yi as f64;
        let u = fade(xf);
        let v = fade(yf);

        let wrap = |a: i64| -> usize { (a & 255) as usize };
        let aa = self.perm[wrap(xi)];
        let ab = self.perm[wrap(xi) + 1];
        let ba = self.perm[wrap(xi + 1)];
        let bb = self.perm[wrap(xi + 1) + 1];

        let x1 = lerp(
            self.grad(aa, xf, yf),
            self.grad(ba, xf - 1.0, yf),
            u,
        );
        let x2 = lerp(
            self.grad(ab, xf, yf - 1.0),
            self.grad(bb, xf - 1.0, yf - 1.0),
            u,
        );
        // grad 2B nokta · vektör → maks ~sqrt(2); [-1,1]'e sıkıştır
        lerp(x1, x2, v) * 0.7071
    }

    /// Fraktal toplam (fBm): oktav arttıkça frekans ×lacunarity, genlik ×gain.
    pub fn fbm(&self, x: f64, y: f64, octaves: u32, lacunarity: f64, gain: f64) -> f64 {
        let mut amp = 1.0;
        let mut freq = 1.0;
        let mut sum = 0.0;
        let mut norm = 0.0;
        for _ in 0..octaves {
            sum += amp * self.noise(x * freq, y * freq);
            norm += amp;
            amp *= gain;
            freq *= lacunarity;
        }
        sum / norm
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix_is_deterministic() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn splitmix_differs_by_seed() {
        let mut a = SplitMix64::new(1);
        let mut b = SplitMix64::new(2);
        assert_ne!(a.next_u64(), b.next_u64());
    }

    #[test]
    fn perlin_deterministic() {
        let n1 = Perlin2::new(1234);
        let n2 = Perlin2::new(1234);
        for i in 0..50 {
            let x = i as f64 * 0.37;
            let y = i as f64 * -0.11;
            assert_eq!(n1.noise(x, y), n2.noise(x, y));
        }
    }

    #[test]
    fn perlin_seed_changes_field() {
        let n1 = Perlin2::new(1);
        let n2 = Perlin2::new(2);
        let mut diffs = 0;
        for i in 0..20 {
            // 0.37 kayması: tam lattice noktalarından kaçın (orada noise = 0)
            let x = i as f64 * 0.5 + 0.37;
            if (n1.noise(x, 0.37) - n2.noise(x, 0.37)).abs() > 1e-9 {
                diffs += 1;
            }
        }
        assert!(diffs > 15, "farklı seed büyük ölçüde farklı alan üretmeli");
    }

    #[test]
    fn perlin_in_reasonable_range() {
        let n = Perlin2::new(99);
        for i in 0..2000 {
            let x = i as f64 * 0.173;
            let y = i as f64 * -0.091;
            let v = n.noise(x, y);
            assert!(v >= -1.01 && v <= 1.01, "aralık dışı: {v}");
        }
    }

    #[test]
    fn fbm_deterministic_and_bounded() {
        let n = Perlin2::new(7);
        let a = n.fbm(10.5, -3.25, 4, 2.0, 0.5);
        let b = Perlin2::new(7).fbm(10.5, -3.25, 4, 2.0, 0.5);
        assert_eq!(a, b);
        assert!(a.abs() <= 1.05, "fbm normalizasyonu bozuk: {a}");
    }

    #[test]
    fn perlin_integer_lattice_is_zero() {
        // Perlin'in köşe noktalarında değeri 0 olmalı (fade 0).
        let n = Perlin2::new(5);
        for i in -5..5 {
            let v = n.noise(i as f64, i as f64);
            assert!(v.abs() < 1e-9, "lattice {i} sıfır değil: {v}");
        }
    }
}
