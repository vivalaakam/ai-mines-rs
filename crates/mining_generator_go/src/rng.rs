//! Park-Miller LCG — port of `lua/generation/rng.lua`.

const MODULUS: i64 = 2_147_483_647;
const MULTIPLIER: i64 = 48_271;

#[derive(Clone, Copy, Debug)]
pub enum MixValue<'a> {
    Str(&'a str),
    Int(i64),
}

/// Hashes arbitrary strings/numbers into a seed in `[1, MODULUS-1]`.
pub fn hash_seed(parts: &[MixValue<'_>]) -> i64 {
    let mut hash = 2_166_136_261 % MODULUS;
    for part in parts {
        hash = mix(hash, *part);
    }
    if hash <= 0 {
        hash += MODULUS - 1;
    }
    hash
}

fn mix(mut hash: i64, value: MixValue<'_>) -> i64 {
    match value {
        MixValue::Str(s) => {
            for b in s.bytes() {
                hash = (hash * 31 + i64::from(b)) % MODULUS;
            }
            hash
        }
        MixValue::Int(n) => (hash * 31 + (n % MODULUS)) % MODULUS,
    }
}

#[derive(Clone, Debug)]
pub struct GoRng {
    state: i64,
}

impl GoRng {
    pub fn new(seed: i64) -> Self {
        let mut state = seed % MODULUS;
        if state <= 0 {
            state += MODULUS - 1;
        }
        Self { state }
    }

    /// Uniform float in `[0, 1)`.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f64 {
        self.state = (self.state * MULTIPLIER) % MODULUS;
        self.state as f64 / MODULUS as f64
    }

    /// Inclusive integer range `[min, max]`.
    pub fn next_int(&mut self, min: i32, max: i32) -> i32 {
        let span = (max - min + 1) as f64;
        min + (self.next() * span).floor() as i32
    }

    /// 1-based index into `weights`, or `None` if all zero.
    pub fn weighted_index(&mut self, weights: &[u32]) -> Option<usize> {
        let total: u32 = weights.iter().sum();
        if total == 0 {
            return None;
        }
        let roll = self.next() * f64::from(total);
        let mut acc = 0.0;
        for (i, w) in weights.iter().enumerate() {
            acc += f64::from(*w);
            if roll < acc {
                return Some(i + 1);
            }
        }
        Some(weights.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_stream() {
        let mut a = GoRng::new(42);
        let mut b = GoRng::new(42);
        for _ in 0..8 {
            assert_eq!(a.next(), b.next());
        }
    }

    #[test]
    fn hash_seed_stable() {
        let s = hash_seed(&[
            MixValue::Str("seed-abc"),
            MixValue::Int(1),
            MixValue::Int(1),
            MixValue::Int(0),
            MixValue::Int(0),
        ]);
        assert!((1..MODULUS).contains(&s));
    }
}
