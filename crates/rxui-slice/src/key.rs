//! Keys of the application, and the places that they name.
//!
//! A key can borrow, as in `.key(id.as_str())`, so nothing stores it. What is stored is a hash of 128
//! bits, whose start is random for each thread. Two different keys then have the same one with a chance
//! of 1 to 2^128, and nobody can choose keys that do. The content of `ui.switch` and `ui.dialog`, which
//! can hold a whole document, compares the item itself instead.
use std::{
    hash::{BuildHasher, Hash, Hasher, RandomState},
    num::NonZeroU64,
};

/// Names an element, a state or a place. It has 128 bits, and [`Option`] needs no more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct KeyId(NonZeroU64, u64);
struct Start {
    states: [RandomState; 2],
    /// Four random numbers, for [`Join`]. The last two are odd.
    numbers: [u64; 4],
}
thread_local! {
    static START: Start = {
        let states = [RandomState::new(), RandomState::new()];
        let number = |n: usize| states[n % 2].hash_one(n) | (n / 2) as u64;
        Start { numbers: [number(0), number(1), number(2), number(3)], states }
    };
}
impl KeyId {
    /// The hash of a key. Within one thread, it is always the same.
    pub fn of(key: impl Hash) -> Self {
        let [a, b] = START.with(|start| {
            start.states.each_ref().map(|start| {
                let mut hasher = start.build_hasher();
                key.hash(&mut hasher);
                hasher.finish()
            })
        });
        // One number of 2^64 has to stand for another one.
        Self(NonZeroU64::new(a).unwrap_or(NonZeroU64::MIN), b)
    }
    /// For something that has a number already, such as a view.
    pub fn of_id(id: u32) -> Self {
        Self(NonZeroU64::MIN, id.into())
    }
    /// The hash of places in the code and other [`KeyId`]s. It is much faster than [`Self::of`], but
    /// not made for what a user or a network can choose.
    pub fn join(parts: impl Hash) -> Self {
        let mut join = START.with(|start| Join(start.numbers));
        parts.hash(&mut join);
        let [a, b, ..] = join.0;
        Self(NonZeroU64::new(a).unwrap_or(NonZeroU64::MIN), b)
    }
}
/// Two independent hashes of 64 bits in one pass, by multiplication with random numbers.
struct Join([u64; 4]);
impl Hasher for Join {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            self.write_u64(u64::from_le_bytes(word));
        }
        // Zeros at the end count.
        self.write_u64(bytes.len() as u64);
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(n.into());
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n.into());
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        let fold = |state: u64, by: u64| {
            let wide = u128::from(state ^ n) * u128::from(by);
            (wide as u64 ^ (wide >> 64) as u64).rotate_left(23)
        };
        let [a, b, by_a, by_b] = self.0;
        self.0 = [fold(a, by_a), fold(b, by_b), by_a, by_b];
    }
    fn finish(&self) -> u64 {
        self.0[0]
    }
}
