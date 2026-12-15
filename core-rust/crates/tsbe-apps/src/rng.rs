//! Deterministic randomness for the app features, ported from `apps/core/random.ts`.
//!
//! Mulberry32: small, fast and good enough for simulation, *not* for keys. Real
//! key material comes from the host's CSPRNG.

#[derive(Clone, Copy, Debug)]
pub struct Rng {
    state: u32,
}

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng { state: seed }
    }

    pub fn next_u32(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        t ^ (t >> 14)
    }

    pub fn float(&mut self) -> f64 {
        self.next_u32() as f64 / 4_294_967_296.0
    }

    pub fn int(&mut self, min: i64, max: i64) -> Result<i64, String> {
        if max < min {
            return Err(format!("empty range {min}..{max}"));
        }
        let span = (max - min + 1) as u64;
        Ok(min + (self.next_u32() as u64 % span) as i64)
    }

    pub fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| (self.next_u32() & 0xff) as u8).collect()
    }

    pub fn pick<T: Copy>(&mut self, items: &[T]) -> Result<T, String> {
        if items.is_empty() {
            return Err("cannot pick from an empty list".to_string());
        }
        let index = self.int(0, items.len() as i64 - 1)? as usize;
        Ok(items[index])
    }

    /// Fisher-Yates, in place.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.int(0, i as i64).unwrap_or(0) as usize;
            items.swap(i, j);
        }
    }
}
