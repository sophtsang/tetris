use crate::resources::Tetromino;
use rand::{SeedableRng, seq::SliceRandom};
use rand_xoshiro::Xoshiro128PlusPlus;

type RngAlgorithm = Xoshiro128PlusPlus;

#[derive(Clone, Debug)]
pub struct PieceGenerator {
    bag: [Tetromino; 7],
    idx: usize,
    rng: RngAlgorithm,
}

impl PieceGenerator {
    pub fn new(mut bag: [Tetromino; 7], seed: <RngAlgorithm as SeedableRng>::Seed) -> Self {
        let mut rng = RngAlgorithm::from_seed(seed);
        bag.shuffle(&mut rng);
        Self { idx: 0, bag, rng }
    }

    // for getting a new piece, update randomized iter
    pub fn next(&mut self) {
        self.idx += 1;
        if self.idx >= self.bag.len() {
            self.bag.shuffle(&mut self.rng); // 
            // start over, s.t. we get index 0 again
            self.idx = 0;
        }
    }

    // then call cur to get the piece
    pub fn cur(&self) -> &Tetromino {
        // remember that bag contains the Tetromino pieces
        &self.bag[self.idx]
    }
}

/// Expands the u64 seed from `GAME_START` into the 16-byte seed the game uses
/// (`Config::random_seed`), using rand_core's default `seed_from_u64` (PCG32
/// fill), the method the TA linked.
///
/// Do not use `Xoshiro128PlusPlus::seed_from_u64(seed)` instead: rand_xoshiro
/// overrides it with SplitMix64, which gives different bytes.
pub fn seed_bytes_from_u64(seed: u64) -> [u8; 16] {
    /// Stand-in RNG that just keeps the seed bytes it was given.
    struct SeedBytes([u8; 16]);
    impl SeedableRng for SeedBytes {
        type Seed = [u8; 16];
        fn from_seed(seed: Self::Seed) -> Self {
            SeedBytes(seed)
        }
    }
    SeedBytes::seed_from_u64(seed).0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rand_core 0.6.4's default `seed_from_u64`, the method the TA linked.
    fn reference_pcg32_fill(mut state: u64) -> [u8; 16] {
        const MUL: u64 = 6364136223846793005;
        const INC: u64 = 11634580027462260723;
        let mut seed = [0u8; 16];
        for chunk in seed.chunks_mut(4) {
            state = state.wrapping_mul(MUL).wrapping_add(INC);
            let xorshifted = (((state >> 18) ^ state) >> 27) as u32;
            let rot = (state >> 59) as u32;
            let x = xorshifted.rotate_right(rot);
            chunk.copy_from_slice(&x.to_le_bytes()[..chunk.len()]);
        }
        seed
    }

    #[test]
    fn seed_bytes_match_rand_core_reference() {
        for seed in [0, 1, 420, u64::MAX] {
            assert_eq!(seed_bytes_from_u64(seed), reference_pcg32_fill(seed));
        }
    }
}
