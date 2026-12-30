//! The random numbers of `RAND`, reproducible from a seed (journal D-011).

/// SplitMix64: a 64-bit state, and one number per step. Every seed is valid.
///
/// Written here rather than taken from the `rand` crate, whose generators may change from
/// one version to the next: the same seed must always replay the same match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Random(u64);

impl Random {
    /// A generator that always gives the same numbers for the same `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next number, anywhere in the range of `i64`.
    pub fn draw(&mut self) -> i64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        // The same 64 bits, read as a signed number.
        i64::from_ne_bytes(z.to_ne_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_sequence() {
        // The first outputs of the reference SplitMix64 for the seed 1234567.
        let mut random = Random::new(1_234_567);
        let drawn: Vec<u64> = (0..3)
            .map(|_| u64::from_ne_bytes(random.draw().to_ne_bytes()))
            .collect();
        assert_eq!(
            drawn,
            [
                6_457_827_717_110_365_317,
                3_203_168_211_198_807_973,
                9_817_491_932_198_370_423,
            ]
        );
    }
}
