//! Checked backing sizes shared by retained-memory quotes and physical visitors.
//!
//! Sizes are allocator request bytes. Inline handles and allocator-specific
//! bookkeeping are outside the layout. Shared backing is counted per holder
//! by quotes; visitors can deduplicate by allocation identity.

use std::alloc::{Layout, LayoutError};

/// Bytes of a single Arc holding a sized payload.
pub fn arc_bytes<T>() -> Option<usize> {
    arc_slice_bytes::<T>(1)
}

/// Bytes of an Arc holding a dynamically laid-out payload.
pub fn arc_payload_bytes(payload: Layout) -> Option<usize> {
    Some(arc_layout(payload).ok()?.size())
}

/// Padded allocation layout of Arc backing.
pub fn arc_layout(payload: Layout) -> Result<Layout, LayoutError> {
    let (layout, _) = Layout::new::<[std::sync::atomic::AtomicUsize; 2]>().extend(payload)?;
    Ok(layout.pad_to_align())
}

/// Bytes of an Arc slice, including reference counts and alignment padding.
pub fn arc_slice_bytes<T>(len: usize) -> Option<usize> {
    arc_payload_bytes(Layout::array::<T>(len).ok()?)
}

pub(crate) fn live_arc_slice_bytes<T>(len: usize) -> usize {
    arc_slice_bytes::<T>(len).expect("live Arc slice layout")
}

/// Bytes of Arc text, including its header even when the text is empty.
pub fn arc_str_bytes(len: usize) -> Option<usize> {
    arc_slice_bytes::<u8>(len)
}

/// Bytes of an owned buffer with this capacity. Strings use the byte layout.
pub fn vec_bytes<T>(capacity: usize) -> Option<usize> {
    Some(Layout::array::<T>(capacity).ok()?.size())
}

/// Allocation of an independent owned String copied from borrowed text.
pub fn copied_str_bytes(text: &str) -> usize {
    // A live str fits in a byte buffer of exactly its length.
    live_vec_bytes::<u8>(text.len())
}

pub(crate) fn live_vec_bytes<T>(capacity: usize) -> usize {
    vec_bytes::<T>(capacity).expect("live Vec layout")
}
