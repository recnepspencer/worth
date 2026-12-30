//! The verified primitives every column decode goes through: little-endian
//! integer bijections, checked offsets, element-count admission, the initial
//! reservation ceiling, and canonical boolean tags.
//!
//! `python3 tools/verus/run_verus.py check crates/worth-value/src/codec/kernel/mod.rs
//! --crate-type lib` proves these exact bodies; `cargo` compiles them with the
//! proof erased. Generic composition over user types is exercised by the
//! crate's property tests.

#![allow(unexpected_cfgs)]
#![allow(
    clippy::unnecessary_cast,
    reason = "the verifier reasons about explicit widths"
)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
#[macro_use]
#[path = "../../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_items! {
    /// The most elements a decoder reserves before it has read any of them.
    pub const PREALLOCATION_LIMIT: usize = 1024;
}

#[cfg(verus_keep_ghost)]
verus! {
    global size_of usize == 8;

    /// The integer four little-endian bytes name.
    pub open spec fn le_u32(b0: u8, b1: u8, b2: u8, b3: u8) -> u32 {
        (b0 as u32) | ((b1 as u32) << 8u32) | ((b2 as u32) << 16u32) | ((b3 as u32) << 24u32)
    }

    pub open spec fn spec_bool_byte(value: bool) -> u8 {
        if value { 1u8 } else { 0u8 }
    }
}

verus_fn! {
    /// The four little-endian bytes of `value`.
    pub fn u32_to_le(value: u32) -> (bytes: (u8, u8, u8, u8));
    ensures { le_u32(bytes.0, bytes.1, bytes.2, bytes.3) == value, }
    body {
        // Each masked lane is at most 0xff, so `try_from` never takes the
        // neutral fallback (proved below).
        let bytes = (
            u8::try_from(value & 0xffu32).unwrap_or(0),
            u8::try_from((value >> 8u32) & 0xffu32).unwrap_or(0),
            u8::try_from((value >> 16u32) & 0xffu32).unwrap_or(0),
            u8::try_from((value >> 24u32) & 0xffu32).unwrap_or(0),
        );
        verified! {
            assert(value & 0xffu32 <= 255 && (value >> 8u32) & 0xffu32 <= 255
                && (value >> 16u32) & 0xffu32 <= 255 && (value >> 24u32) & 0xffu32 <= 255
                && ((((value & 0xffu32) as u8) as u32)
                    | (((((value >> 8u32) & 0xffu32) as u8) as u32) << 8u32)
                    | (((((value >> 16u32) & 0xffu32) as u8) as u32) << 16u32)
                    | (((((value >> 24u32) & 0xffu32) as u8) as u32) << 24u32)) == value) by (bit_vector);
        }
        bytes
    }
}

verus_fn! {
    /// The integer four little-endian bytes name; every byte string is the
    /// encoding of exactly the value it decodes to.
    pub fn u32_from_le(b0: u8, b1: u8, b2: u8, b3: u8) -> (value: u32);
    ensures {
        value == le_u32(b0, b1, b2, b3),
        (value as u8, (value >> 8u32) as u8, (value >> 16u32) as u8, (value >> 24u32) as u8) == (b0, b1, b2, b3),
    }
    body {
        let value = u32::from(b0) | (u32::from(b1) << 8u32) | (u32::from(b2) << 16u32) | (u32::from(b3) << 24u32);
        verified! {
            assert((((b0 as u32) | ((b1 as u32) << 8u32) | ((b2 as u32) << 16u32) | ((b3 as u32) << 24u32)) as u8) == b0) by (bit_vector);
            assert(((((b0 as u32) | ((b1 as u32) << 8u32) | ((b2 as u32) << 16u32) | ((b3 as u32) << 24u32)) >> 8u32) as u8) == b1) by (bit_vector);
            assert(((((b0 as u32) | ((b1 as u32) << 8u32) | ((b2 as u32) << 16u32) | ((b3 as u32) << 24u32)) >> 16u32) as u8) == b2) by (bit_vector);
            assert(((((b0 as u32) | ((b1 as u32) << 8u32) | ((b2 as u32) << 16u32) | ((b3 as u32) << 24u32)) >> 24u32) as u8) == b3) by (bit_vector);
        }
        value
    }
}

verus_fn! {
    /// The end of `length` bytes starting at `at`, if they lie within `total`.
    pub fn checked_span(at: usize, length: usize, total: usize) -> (end: Option<usize>);
    ensures {
        end is Some <==> at as int + length as int <= total as int,
        end matches Some(end) ==> end as int == at as int + length as int,
    }
    body {
        if at <= total && length <= total - at { Some(at + length) } else { None }
    }
}

verus_fn! {
    /// Admits `count` elements of at least `min_wire_bytes` each only if they
    /// can all fit in the `remaining` input bytes.
    pub fn admit_count(count: u32, remaining: usize, min_wire_bytes: usize) -> (admitted: Option<usize>);
    requires { min_wire_bytes >= 1, }
    ensures {
        admitted is Some <==> count as int * min_wire_bytes as int <= remaining as int,
        admitted matches Some(n) ==> n == count as usize && n as int * min_wire_bytes as int <= remaining as int,
    }
    body {
        let limit = remaining / min_wire_bytes;
        verified! {
            let (c, r, m) = (count as int, remaining as int, min_wire_bytes as int);
            assert(c <= r / m ==> c * m <= r) by (nonlinear_arith) requires m >= 1, r >= 0, c >= 0;
            assert(c * m <= r ==> c <= r / m) by (nonlinear_arith) requires m >= 1, r >= 0, c >= 0;
        }
        match usize::try_from(count).ok() {
            Some(admitted) if admitted <= limit => Some(admitted),
            Some(_) | None => None,
        }
    }
}

verus_fn! {
    /// The initial reservation for `count` decoded elements: never above
    /// [`PREALLOCATION_LIMIT`], so a forged count cannot force a large
    /// allocation before the elements are actually present.
    pub fn prealloc_capacity(count: usize) -> (capacity: usize);
    ensures {
        capacity <= 1024,
        capacity <= count,
        count <= 1024 ==> capacity == count,
    }
    body {
        if count < PREALLOCATION_LIMIT { count } else { PREALLOCATION_LIMIT }
    }
}

verus_fn! {
    /// The canonical byte of a boolean or option tag.
    pub fn bool_to_byte(value: bool) -> (byte: u8);
    ensures { byte == spec_bool_byte(value), }
    body { if value { 1 } else { 0 } }
}

verus_fn! {
    /// Admits only `0` and `1`; whatever it admits re-encodes to the same byte.
    pub fn bool_from_byte(byte: u8) -> (value: Option<bool>);
    ensures {
        value is Some <==> byte <= 1,
        value matches Some(v) ==> spec_bool_byte(v) == byte,
    }
    body {
        match byte {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
