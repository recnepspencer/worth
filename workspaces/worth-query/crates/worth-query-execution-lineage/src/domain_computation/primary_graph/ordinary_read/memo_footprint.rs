//! Heap backing owned by a memoized answer, beyond the answer's inline layout.
use worth_foundational::allocation_layout::vec_bytes;

/// The additional allocator request bytes retained by a memoized value.
/// The quote must bound the backing throughout retention. Count shared backing
/// per holder. Query counts the value's own Arc
/// allocation, so even an answer with no backing carries a positive charge.
pub trait MemoFootprint {
    fn owned_retained_bytes(&self) -> usize;
}

macro_rules! inline_footprint {
    ($($value:ty),* $(,)?) => {$(
        impl MemoFootprint for $value {
            fn owned_retained_bytes(&self) -> usize { 0 }
        }
    )*};
}

inline_footprint!(
    (),
    bool,
    char,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    f32,
    f64,
);

impl MemoFootprint for String {
    fn owned_retained_bytes(&self) -> usize {
        vec_bytes::<u8>(self.capacity()).expect("live string layout")
    }
}

impl<T: MemoFootprint> MemoFootprint for Vec<T> {
    fn owned_retained_bytes(&self) -> usize {
        self.iter().fold(
            vec_bytes::<T>(self.capacity()).expect("live vector layout"),
            |bytes, value| bytes.saturating_add(value.owned_retained_bytes()),
        )
    }
}

impl<T: MemoFootprint> MemoFootprint for Option<T> {
    fn owned_retained_bytes(&self) -> usize {
        self.as_ref().map_or(0, MemoFootprint::owned_retained_bytes)
    }
}

impl<L: MemoFootprint, R: MemoFootprint> MemoFootprint for (L, R) {
    fn owned_retained_bytes(&self) -> usize {
        self.0
            .owned_retained_bytes()
            .saturating_add(self.1.owned_retained_bytes())
    }
}
