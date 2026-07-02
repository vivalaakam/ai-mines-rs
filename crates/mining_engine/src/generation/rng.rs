//! Детерминированный seed-based RNG (splitmix64) без внешних зависимостей.
//!
//! Фундамент для генерации чанков (T3.3): одинаковый seed + generator_version
//! должны давать идентичный поток чисел.

/// Сводит произвольные части в детерминированный 64-битный seed.
pub fn hash_seed(seed_phrase: &str, parts: &[&str]) -> u64 {
    let mut key = seed_phrase.to_string();
    for part in parts {
        key.push('|');
        key.push_str(part);
    }
    fnv1a_64(&key)
}

/// FNV-1a 64-бит: хэширует строку в `u64`.
///
/// `offset_basis = 0xcbf29ce484222325`, `prime = 0x100000001b3`, обход байт
/// строки с `wrapping_mul`/`wrapping_xor`. Детерминированно: одинаковые входы
/// дают одинаковый u64.
fn fnv1a_64(s: &str) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const PRIME: u64 = 0x100000001b3;
    let mut hash: u64 = OFFSET_BASIS;
    for &b in s.as_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Сводит параметры чанка в детерминированный 64-битный seed.
///
/// Формула: `seedPhrase + levelDepth + chunkX + chunkY + generatorVersion`
/// (склеена через `|`). Одинаковые входы → одинаковый u64.
pub fn chunk_seed(
    seed_phrase: &str,
    level: u32,
    chunk_x: i32,
    chunk_y: i32,
    generator_version: u32,
) -> u64 {
    let key = format!(
        "{}|{}|{}|{}|{}",
        seed_phrase, level, chunk_x, chunk_y, generator_version
    );
    fnv1a_64(&key)
}

/// Генератор на базе splitmix64: детерминированный поток u64 из state.
pub struct SeedRng {
    state: u64,
}

impl SeedRng {
    /// Инициализация state = seed. splitmix64 корректно работает и с 0,
    /// поэтому special-case не нужен.
    pub fn from_seed(seed: u64) -> Self {
        Self { state: seed }
    }

    /// splitmix64: advance + mix. Возвращает следующее u64.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    /// Равномерное значение в `[0, max)`.
    ///
    /// # Panics
    /// Паникует, если `max == 0` — ошибка вызывающего.
    ///
    // ponytail: modulo bias приемлем для карты; отклонения незаметны.
    pub fn next_range(&mut self, max: u32) -> u32 {
        assert!(max > 0, "next_range: max must be > 0");
        (self.next_u64() % max as u64) as u32
    }

    /// Возвращает f32 в `[0.0, 1.0)`: 24-битная мантисса.
    ///
    // ponytail: 24-бит достаточно для вероятностей генерации.
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_seed_deterministic() {
        let a = chunk_seed("hello", 3, 10, -20, 1);
        let b = chunk_seed("hello", 3, 10, -20, 1);
        assert_eq!(a, b);
    }

    #[test]
    fn chunk_seed_differs_by_input() {
        // Разный chunk_x → разный хэш.
        for x in 0..16i32 {
            let a = chunk_seed("seed", 1, x, 0, 1);
            let b = chunk_seed("seed", 1, x + 1, 0, 1);
            assert_ne!(a, b, "chunk_x collision at {}", x);
        }
        // Разный chunk_y → разный хэш.
        for y in 0..16i32 {
            let a = chunk_seed("seed", 1, 0, y, 1);
            let b = chunk_seed("seed", 1, 0, y + 1, 1);
            assert_ne!(a, b, "chunk_y collision at {}", y);
        }
        // Разный level → разный хэш.
        for lvl in 0..16u32 {
            let a = chunk_seed("seed", lvl, 0, 0, 1);
            let b = chunk_seed("seed", lvl + 1, 0, 0, 1);
            assert_ne!(a, b, "level collision at {}", lvl);
        }
        // Разный generator_version → разный хэш.
        let a = chunk_seed("seed", 1, 0, 0, 1);
        let b = chunk_seed("seed", 1, 0, 0, 2);
        assert_ne!(a, b);
        // Разный seed_phrase → разный хэш.
        let a = chunk_seed("seed", 1, 0, 0, 1);
        let b = chunk_seed("other", 1, 0, 0, 1);
        assert_ne!(a, b);
    }

    #[test]
    fn seed_rng_deterministic() {
        let s = 0xDEADBEEFCAFE1234;
        let mut a = SeedRng::from_seed(s);
        let mut b = SeedRng::from_seed(s);
        for _ in 0..8 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn next_range_in_bounds() {
        let mut rng = SeedRng::from_seed(42);
        let max = 10u32;
        for _ in 0..1000 {
            let v = rng.next_range(max);
            assert!(v < max, "next_range out of bounds: {}", v);
        }
    }

    #[test]
    fn next_f32_in_range() {
        let mut rng = SeedRng::from_seed(7);
        for _ in 0..1000 {
            let v = rng.next_f32();
            assert!((0.0..1.0).contains(&v), "next_f32 out of [0,1): {}", v);
        }
    }
}
