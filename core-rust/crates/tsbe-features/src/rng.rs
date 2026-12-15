//! Deterministic randomness, ported bit-for-bit from `games/core/rng.ts`.
//!
//! The TypeScript core uses Mulberry32 because it is small and exactly
//! reproducible. A port that merely "looks random" would desynchronise saves
//! between the two implementations, so every operation here is the same wrapping
//! 32-bit arithmetic the TS version relies on (including JS `ToInt32` after the
//! un-masked addition).

/// A seeded stream. Two instances with the same seed agree forever.
pub struct Rng {
    state: u32,
}

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng { state: seed }
    }

    /// Uniform float in `[0, 1)`.
    pub fn float(&mut self) -> f64 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        // TS does `t ^= t + Math.imul(...)`; the sum is coerced back to int32 by
        // the XOR, which is exactly a wrapping add here.
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4_294_967_296.0
    }

    /// Integer in `[min, max]`, inclusive.
    pub fn int(&mut self, min: i64, max: i64) -> i64 {
        min + (self.float() * ((max - min + 1) as f64)).floor() as i64
    }

    pub fn bool(&mut self, p: f64) -> bool {
        self.float() < p
    }

    /// One element chosen uniformly; mirrors `Rng.pick`.
    pub fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        if items.is_empty() {
            return None;
        }
        let index = (self.float() * items.len() as f64).floor() as usize;
        items.get(index.min(items.len() - 1)).copied()
    }

    /// An independent stream derived from a label and this stream's position.
    /// Mirrors `Rng.stream`, so a label that adds a roll cannot shift another
    /// system's sequence.
    pub fn stream(&mut self, label: &str) -> Rng {
        let stamp = format!("{}:{:.9}", label, self.float());
        let seed = hash_string(&stamp) ^ (self.float() * 4_294_967_296.0) as u32;
        Rng::new(seed)
    }

    /// A weighted pick from `(value, weight)` pairs, in table order.
    ///
    /// Negative weights count as zero, matching `Math.max(0, w)` in the TS
    /// version. The last entry wins if rounding leaves the remainder above zero,
    /// which is why the order of the table matters for reproducibility.
    pub fn weighted<T: Copy>(&mut self, entries: &[(T, f64)]) -> Option<T> {
        let total: f64 = entries.iter().map(|(_, weight)| weight.max(0.0)).sum();
        if total <= 0.0 {
            return None;
        }
        let mut roll = self.float() * total;
        for (value, weight) in entries {
            roll -= weight.max(0.0);
            if roll <= 0.0 {
                return Some(*value);
            }
        }
        entries.last().map(|(value, _)| *value)
    }
}

/// FNV-1a over UTF-8 bytes, matching `hashString`.
pub fn hash_string(text: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for byte in text.bytes() {
        h ^= byte as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_repeats_exactly() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        for _ in 0..64 {
            assert_eq!(a.float(), b.float());
        }
    }

    #[test]
    fn float_stays_in_range() {
        let mut rng = Rng::new(1);
        for _ in 0..10_000 {
            let value = rng.float();
            assert!((0.0..1.0).contains(&value), "out of range: {value}");
        }
    }

    #[test]
    fn known_first_draw() {
        // Pins the TS sequence: the first float of seed 1 is 0.6270739405881613.
        let mut rng = Rng::new(1);
        assert!((rng.float() - 0.627_073_940_588_161_3).abs() < 1e-15);
    }

    #[test]
    fn labels_fork_independent_streams() {
        let mut root = Rng::new(3);
        let mut war = root.stream("war");
        let mut weather = root.stream("weather");
        assert_ne!(war.float(), weather.float());
    }
}
