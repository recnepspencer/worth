//! The court's only source of randomness: a seeded `xoshiro256**`
//! generator whose state is expanded from one `u64` through `SplitMix64`.
//! Every draw is a pure function of the seed, so a simulator replays
//! bit-for-bit from the seed alone.

/// `SplitMix64`: expands one seed word into a stream of well-mixed words.
#[derive(Clone, Debug)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// `xoshiro256**` seeded from a single `u64`.
#[derive(Clone, Debug)]
pub struct Rng {
    state: [u64; 4],
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut mix = SplitMix64::new(seed);
        let state = [
            mix.next_u64(),
            mix.next_u64(),
            mix.next_u64(),
            mix.next_u64(),
        ];
        Self { state }
    }

    pub fn next_u64(&mut self) -> u64 {
        let [s0, s1, s2, s3] = &mut self.state;
        let result = s1.wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = *s1 << 17;
        *s2 ^= *s0;
        *s3 ^= *s1;
        *s1 ^= *s2;
        *s0 ^= *s3;
        *s2 ^= t;
        *s3 = s3.rotate_left(45);
        result
    }

    /// A uniform draw from `0..bound` (Lemire's multiply-shift with
    /// rejection, so no modulo bias). `bound` must be non-zero.
    pub fn below(&mut self, bound: u64) -> u64 {
        assert!(bound > 0, "Rng::below needs a non-empty range");
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let (low, high) = words(u128::from(self.next_u64()) * u128::from(bound));
            if low >= threshold {
                return high;
            }
        }
    }

    /// A uniform index into a collection of `len` items.
    pub fn index(&mut self, len: usize) -> usize {
        // `usize` is at most 64 bits wide, and a draw below `len` fits back
        // into one, so neither fallback is reachable.
        let draw = self.below(u64::try_from(len).unwrap_or(u64::MAX));
        usize::try_from(draw).unwrap_or(0)
    }

    /// A uniform draw from the inclusive range `low..=high`.
    pub fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.below(high - low + 1)
    }

    /// `true` with probability `numerator / denominator`.
    pub fn chance(&mut self, numerator: u64, denominator: u64) -> bool {
        self.below(denominator) < numerator
    }

    /// A uniformly chosen element, or `None` (drawing nothing) when `items`
    /// is empty.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            return None;
        }
        items.get(self.index(items.len()))
    }

    /// An index chosen with probability proportional to its weight.
    pub fn weighted(&mut self, weights: &[u64]) -> usize {
        let total: u64 = weights.iter().sum();
        let mut draw = self.below(total);
        for (index, weight) in weights.iter().enumerate() {
            if draw < *weight {
                return index;
            }
            draw -= weight;
        }
        unreachable!("a draw below the total lands in some weight")
    }

    /// A fresh generator whose stream is independent of this one's.
    pub fn split(&mut self) -> Self {
        Self::new(self.next_u64())
    }

    /// `len` random bytes.
    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len)
            .map(|_| {
                let [low, ..] = self.next_u64().to_le_bytes();
                low
            })
            .collect()
    }
}

/// The low and high 64-bit words of `wide`.
fn words(wide: u128) -> (u64, u64) {
    let [l0, l1, l2, l3, l4, l5, l6, l7, h0, h1, h2, h3, h4, h5, h6, h7] = wide.to_le_bytes();
    (
        u64::from_le_bytes([l0, l1, l2, l3, l4, l5, l6, l7]),
        u64::from_le_bytes([h0, h1, h2, h3, h4, h5, h6, h7]),
    )
}
