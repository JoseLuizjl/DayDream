//! Random values addressed by index, so that strand 812 looks the same no
//! matter how many strands are built or on which thread.

use glam::Vec3;

pub fn hash(seed: u32, a: u32, b: u32) -> u32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ a.wrapping_mul(0x85EB_CA6B) ^ b.wrapping_mul(0xC2B2_AE35) ^ 0x27D4_EB2F;
    x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
    x = (x ^ (x >> 12)).wrapping_mul(0x297A_2D39);
    x ^ (x >> 15)
}

/// Uniform in 0..1.
pub fn unit(seed: u32, a: u32, b: u32) -> f32 {
    (hash(seed, a, b) >> 8) as f32 / (1u32 << 24) as f32
}

/// Uniform in -1..1.
pub fn signed(seed: u32, a: u32, b: u32) -> f32 {
    unit(seed, a, b) * 2.0 - 1.0
}

/// Roughly normal with unit variance.
pub fn gaussian(seed: u32, a: u32, b: u32) -> f32 {
    (0..6).map(|k| unit(seed, a, b.wrapping_mul(6).wrapping_add(k))).sum::<f32>() * 1.414 - 4.243
}

/// Smooth vector noise along a strand.
pub fn drift(seed: u32, strand: u32, x: f32) -> Vec3 {
    let i = x.floor();
    let f = x - i;
    let f = f * f * (3.0 - 2.0 * f);
    let knot = |k: u32| Vec3::new(signed(seed, strand, k * 3), signed(seed, strand, k * 3 + 1), signed(seed, strand, k * 3 + 2));
    knot(i as u32).lerp(knot(i as u32 + 1), f)
}
