//! Checked backing sizes shared by retained-memory quotes and physical visitors.
//!
//! Sizes are allocator request bytes. Inline handles and allocator-specific
//! bookkeeping are outside the layout. Shared backing is counted per holder
//! by quotes; visitors can deduplicate by allocation identity.

use std::alloc::{Layout, LayoutError};

/// Bytes of a single Arc holding a sized payload.
pub const fn arc_bytes<T>() -> Option<usize> {
    arc_payload_bytes(Layout::new::<T>())
}

/// Bytes of an Arc holding a dynamically laid-out payload.
pub const fn arc_payload_bytes(payload: Layout) -> Option<usize> {
    match arc_layout(payload) {
        Ok(layout) => Some(layout.size()),
        Err(_) => None,
    }
}

/// Padded allocation layout of Arc backing.
pub const fn arc_layout(payload: Layout) -> Result<Layout, LayoutError> {
    reference_counted_layout(
        Layout::new::<[std::sync::atomic::AtomicUsize; 2]>(),
        payload,
    )
}

/// Bytes of an Rc with a sized payload and two non-atomic reference counts.
pub const fn rc_bytes<T>() -> Option<usize> {
    match reference_counted_layout(Layout::new::<[usize; 2]>(), Layout::new::<T>()) {
        Ok(layout) => Some(layout.size()),
        Err(_) => None,
    }
}

const fn reference_counted_layout(header: Layout, payload: Layout) -> Result<Layout, LayoutError> {
    match header.extend(payload) {
        Ok((layout, _)) => Ok(layout.pad_to_align()),
        Err(error) => Err(error),
    }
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
