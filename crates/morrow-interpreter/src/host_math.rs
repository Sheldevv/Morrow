//! Host implementations for `std.math`: pure math helpers, a deterministic
//! seeded PRNG, and coordinate noise functions.
//!
//! The PRNG and noise algorithms are mirrored in the native C runtime so the
//! interpreter, bytecode VM, VM-fused runtime and native executables produce
//! the same values for the same seed and coordinates.

const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const C2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const NOISE_SEED: u64 = 0x6A09_E667_F3BC_C908;
const UNIT: f64 = 1.0 / 9_007_199_254_740_992.0; // 2^-53
const SQRT2_OVER_2: f64 = 0.707_106_781_186_547_6;

pub fn constant(name: &str) -> Option<f64> {
    match name {
        "PI" => Some(std::f64::consts::PI),
        "TAU" => Some(std::f64::consts::TAU),
        "E" => Some(std::f64::consts::E),
        _ => None,
    }
}

pub fn is_builtin(name: &str) -> bool {
    matches!(
        name,
        "abs"
            | "min"
            | "max"
            | "clamp"
            | "sqrt"
            | "cbrt"
            | "pow"
            | "exp"
            | "ln"
            | "log2"
            | "log10"
            | "sin"
            | "cos"
            | "tan"
            | "asin"
            | "acos"
            | "atan"
            | "atan2"
            | "sinh"
            | "cosh"
            | "tanh"
            | "floor"
            | "ceil"
            | "round"
            | "trunc"
            | "hypot"
            | "sign"
            | "lerp"
            | "inverseLerp"
            | "remap"
            | "smoothstep"
            | "degrees"
            | "radians"
            | "isNaN"
            | "isInfinite"
            | "gcd"
            | "lcm"
            | "isPrime"
            | "factorial"
            | "seed"
            | "random"
            | "randomRange"
            | "randomInt"
            | "randomBool"
            | "randomNormal"
            | "randomGaussian"
            | "noise"
            | "noise2"
            | "perlin"
            | "perlin2"
            | "fbm"
            | "fbm1"
    )
}

pub struct MathRng {
    state: u64,
}

/// A fresh seed for one program run. Explicit `seed(value)` calls stay
/// deterministic; this value only picks the starting state for runs that do
/// not seed the generator.
fn fresh_seed() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let step = COUNTER.fetch_add(1, Ordering::Relaxed);
        let marker = 0u8;
        mix64(NOISE_SEED ^ step.wrapping_mul(GAMMA) ^ (&marker as *const u8 as usize as u64))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        let pid = std::process::id() as u64;
        let marker = 0u8;
        mix64(nanos ^ pid.wrapping_mul(GAMMA) ^ (&marker as *const u8 as usize as u64))
    }
}

impl MathRng {
    pub fn new() -> Self {
        Self {
            state: fresh_seed(),
        }
    }

    pub fn seed(&mut self, value: i64) {
        self.state = value as u64;
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GAMMA);
        mix64(self.state)
    }

    pub fn random(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * UNIT
    }

    pub fn random_range(&mut self, min: f64, max: f64) -> Result<f64, String> {
        if min > max {
            return Err("randomRange: min must not be greater than max".into());
        }
        Ok(min + self.random() * (max - min))
    }

    pub fn random_int(&mut self, min: i64, max: i64) -> Result<i64, String> {
        if min > max {
            return Err("randomInt: min must not be greater than max".into());
        }
        let span = (max as u64).wrapping_sub(min as u64).wrapping_add(1);
        let next = self.next_u64();
        let offset = if span == 0 { next } else { next % span };
        Ok((min as u64).wrapping_add(offset) as i64)
    }

    pub fn random_bool(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }

    pub fn random_gaussian(&mut self) -> f64 {
        let u1 = 1.0 - self.random();
        let u2 = self.random();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    pub fn random_normal(&mut self, mean: f64, stddev: f64) -> f64 {
        mean + stddev * self.random_gaussian()
    }
}

impl Default for MathRng {
    fn default() -> Self {
        Self::new()
    }
}

fn mix64(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn hash1(index: i64) -> u64 {
    mix64((index as u64).wrapping_mul(GAMMA) ^ NOISE_SEED)
}

fn hash2(x: i64, y: i64) -> u64 {
    mix64((x as u64).wrapping_mul(GAMMA) ^ (y as u64).wrapping_mul(C2) ^ NOISE_SEED)
}

fn hash_unit(hash: u64) -> f64 {
    ((hash >> 11) as f64) * UNIT
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

pub fn value_noise(x: f64) -> f64 {
    let base = x.floor();
    let ix = base as i64;
    let fx = x - base;
    let a = hash_unit(hash1(ix));
    let b = hash_unit(hash1(ix.wrapping_add(1)));
    lerp(a, b, fade(fx))
}

pub fn value_noise2(x: f64, y: f64) -> f64 {
    let bx = x.floor();
    let by = y.floor();
    let ix = bx as i64;
    let iy = by as i64;
    let fx = x - bx;
    let fy = y - by;
    let a = hash_unit(hash2(ix, iy));
    let b = hash_unit(hash2(ix.wrapping_add(1), iy));
    let c = hash_unit(hash2(ix, iy.wrapping_add(1)));
    let d = hash_unit(hash2(ix.wrapping_add(1), iy.wrapping_add(1)));
    lerp(lerp(a, b, fade(fx)), lerp(c, d, fade(fx)), fade(fy))
}

fn gradient(index: u64) -> (f64, f64) {
    match index & 7 {
        0 => (1.0, 0.0),
        1 => (SQRT2_OVER_2, SQRT2_OVER_2),
        2 => (0.0, 1.0),
        3 => (-SQRT2_OVER_2, SQRT2_OVER_2),
        4 => (-1.0, 0.0),
        5 => (-SQRT2_OVER_2, -SQRT2_OVER_2),
        6 => (0.0, -1.0),
        _ => (SQRT2_OVER_2, -SQRT2_OVER_2),
    }
}

pub fn perlin(x: f64) -> f64 {
    let base = x.floor();
    let ix = base as i64;
    let fx = x - base;
    let g0 = if hash1(ix) & 1 == 0 { 1.0 } else { -1.0 };
    let g1 = if hash1(ix.wrapping_add(1)) & 1 == 0 {
        1.0
    } else {
        -1.0
    };
    let a = g0 * fx;
    let b = g1 * (fx - 1.0);
    lerp(a, b, fade(fx))
}

pub fn perlin2(x: f64, y: f64) -> f64 {
    let bx = x.floor();
    let by = y.floor();
    let ix = bx as i64;
    let iy = by as i64;
    let fx = x - bx;
    let fy = y - by;
    let h00 = hash2(ix, iy);
    let h10 = hash2(ix.wrapping_add(1), iy);
    let h01 = hash2(ix, iy.wrapping_add(1));
    let h11 = hash2(ix.wrapping_add(1), iy.wrapping_add(1));
    let (gx00, gy00) = gradient(h00);
    let (gx10, gy10) = gradient(h10);
    let (gx01, gy01) = gradient(h01);
    let (gx11, gy11) = gradient(h11);
    let n00 = gx00 * fx + gy00 * fy;
    let n10 = gx10 * (fx - 1.0) + gy10 * fy;
    let n01 = gx01 * fx + gy01 * (fy - 1.0);
    let n11 = gx11 * (fx - 1.0) + gy11 * (fy - 1.0);
    let nx0 = lerp(n00, n10, fade(fx));
    let nx1 = lerp(n01, n11, fade(fx));
    lerp(nx0, nx1, fade(fy)) * 1.414_213_562_373_095_1
}

fn check_octaves(octaves: i64) -> Result<usize, String> {
    if !(1..=16).contains(&octaves) {
        return Err("fbm: octaves must be between 1 and 16".into());
    }
    Ok(octaves as usize)
}

pub fn fbm(x: f64, y: f64, octaves: i64) -> Result<f64, String> {
    let octaves = check_octaves(octaves)?;
    let mut total = 0.0;
    let mut amplitude = 1.0;
    let mut normal = 0.0;
    let mut frequency = 1.0;
    for index in 0..octaves {
        total += value_noise2(
            x * frequency + index as f64 * 17.0,
            y * frequency - index as f64 * 13.0,
        ) * amplitude;
        normal += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    Ok(total / normal)
}

pub fn fbm1(x: f64, octaves: i64) -> Result<f64, String> {
    let octaves = check_octaves(octaves)?;
    let mut total = 0.0;
    let mut amplitude = 1.0;
    let mut normal = 0.0;
    let mut frequency = 1.0;
    for index in 0..octaves {
        total += value_noise(x * frequency + index as f64 * 17.0) * amplitude;
        normal += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    Ok(total / normal)
}

pub fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}

pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub fn inverse_lerp(a: f64, b: f64, value: f64) -> f64 {
    let range = b - a;
    if range == 0.0 {
        0.0
    } else {
        (value - a) / range
    }
}

pub fn remap(value: f64, in_min: f64, in_max: f64, out_min: f64, out_max: f64) -> f64 {
    lerp(out_min, out_max, inverse_lerp(in_min, in_max, value))
}

pub fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = clamp((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn gcd(a: i64, b: i64) -> Result<i64, String> {
    let mut x = a.unsigned_abs();
    let mut y = b.unsigned_abs();
    while y != 0 {
        let rest = x % y;
        x = y;
        y = rest;
    }
    if x > i64::MAX as u64 {
        return Err("gcd: result overflows Int".into());
    }
    Ok(x as i64)
}

pub fn lcm(a: i64, b: i64) -> Result<i64, String> {
    if a == 0 || b == 0 {
        return Ok(0);
    }
    let a_abs = a.unsigned_abs() as u128;
    let b_abs = b.unsigned_abs() as u128;
    let divisor = gcd(a, b)? as u128;
    let result = (a_abs / divisor) * b_abs;
    if result > i64::MAX as u128 {
        return Err("lcm: result overflows Int".into());
    }
    Ok(result as i64)
}

pub fn is_prime(n: i64) -> bool {
    if n < 2 {
        return false;
    }
    if n < 4 {
        return true;
    }
    if n % 2 == 0 || n % 3 == 0 {
        return false;
    }
    let mut factor = 5_i64;
    while factor <= n / factor {
        if n % factor == 0 || n % (factor + 2) == 0 {
            return false;
        }
        factor += 6;
    }
    true
}

pub fn factorial(n: i64) -> Result<i64, String> {
    if !(0..=20).contains(&n) {
        return Err("factorial: argument must be between 0 and 20".into());
    }
    let mut result = 1_i64;
    for value in 2..=n {
        result *= value;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_sequence_is_stable() {
        let mut rng = MathRng::new();
        rng.seed(42);
        let first: Vec<f64> = (0..3).map(|_| rng.random()).collect();
        let mut other = MathRng::new();
        other.seed(42);
        let second: Vec<f64> = (0..3).map(|_| other.random()).collect();
        assert_eq!(first, second);
        assert!(first.iter().all(|value| (0.0..1.0).contains(value)));
    }

    #[test]
    fn random_bounds_and_integers() {
        let mut rng = MathRng::new();
        rng.seed(7);
        for _ in 0..100 {
            let value = rng.random_int(-3, 4).unwrap();
            assert!((-3..=4).contains(&value));
            let real = rng.random_range(2.0, 5.0).unwrap();
            assert!((2.0..5.0).contains(&real));
        }
        assert!(rng.random_int(4, 3).is_err());
    }

    #[test]
    fn noise_stays_in_its_documented_range() {
        let mut value = -1.0;
        while value <= 1.0 {
            let n1 = value_noise(value);
            let n2 = value_noise2(value, value * 0.5);
            let p1 = perlin(value);
            let p2 = perlin2(value, value * 0.5);
            assert!((0.0..=1.0).contains(&n1));
            assert!((0.0..=1.0).contains(&n2));
            assert!((-1.5..=1.5).contains(&p1));
            assert!((-1.5..=1.5).contains(&p2));
            let f = fbm(value, value * 0.5, 4).unwrap();
            assert!((0.0..=1.0).contains(&f));
            value += 0.125;
        }
    }

    #[test]
    fn integer_helpers() {
        assert_eq!(gcd(12, 18).unwrap(), 6);
        assert_eq!(lcm(4, 6).unwrap(), 12);
        assert!(is_prime(97));
        assert!(!is_prime(1));
        assert_eq!(factorial(5).unwrap(), 120);
        assert!(factorial(21).is_err());
    }
}
