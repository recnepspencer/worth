//! Find the first exact row in the validated overlay encoding.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::{prelude::*, slice::slice_subrange};

#[cfg(verus_keep_ghost)]
#[path = "header_match.rs"]
mod header_match;
#[cfg(verus_keep_ghost)]
#[path = "row_extent.rs"]
mod row_extent;
#[cfg(not(verus_keep_ghost))]
use super::{header_match, row_extent};

macro_rules! wire_value_size {
    ($rows:ident, $start:ident) => {
        ($rows[$start] as u32) * 0x1000000
            + ($rows[$start + 1] as u32) * 0x10000
            + ($rows[$start + 2] as u32) * 0x100
            + ($rows[$start + 3] as u32)
    };
}

macro_rules! next_row_body {
    ($rows:ident, $start:ident, $key_bytes:ident) => {{
        let Some(header) = $key_bytes.checked_add(4) else {
            return None;
        };
        if $start > $rows.len() || $rows.len() - $start < header {
            return None;
        }
        let size_start = $start + $key_bytes;
        let size = wire_value_size!($rows, size_start) as usize;
        match row_extent::row_end($rows.len() - $start, header, size) {
            Some(extent) => Some(($start + header, $start + extent)),
            None => None,
        }
    }};
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn next_row(rows: &[u8], start: usize, key_bytes: usize) -> Option<(usize, usize)> {
    next_row_body!(rows, start, key_bytes)
}

#[cfg(not(verus_keep_ghost))]
fn slice_subrange(bytes: &[u8], start: usize, end: usize) -> &[u8] {
    &bytes[start..end]
}

macro_rules! scan_row {
    ($rows:ident, $key:ident, $start:ident, $next:ident) => {{
        let Some((value_start, $next)) = next_row($rows, $start, $key.len()) else {
            return None;
        };
        let recorded = slice_subrange($rows, $start, $start + $key.len());
        if header_match::matching_bytes(recorded, $key) {
            return Some(slice_subrange($rows, value_start, $next));
        }
        $start = $next;
    }};
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn lookup<'a>(rows: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let mut start = 0;
    while start < rows.len() {
        scan_row!(rows, key, start, next);
    }
    None
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn value_size(rows: Seq<u8>, size_start: int) -> int {
        (rows[size_start] as int) * 0x1000000
            + (rows[size_start + 1] as int) * 0x10000
            + (rows[size_start + 2] as int) * 0x100
            + (rows[size_start + 3] as int)
    }

    pub open spec fn extent(rows: Seq<u8>, start: int, key_bytes: int) -> Option<(int, int)> {
        let value_start = start + key_bytes + 4;
        let end = value_start + value_size(rows, start + key_bytes);
        if 0 <= start && 0 <= key_bytes && value_start <= rows.len() && end <= rows.len() {
            Some((value_start, end))
        } else {
            None
        }
    }

    fn next_row(rows: &[u8], start: usize, key_bytes: usize) -> (bounds: Option<(usize, usize)>)
        ensures
            bounds.is_none() <==> extent(rows@, start as int, key_bytes as int).is_none(),
            bounds.is_some() ==> {
                let (value_start, end) = bounds.unwrap();
                extent(rows@, start as int, key_bytes as int) == Some((value_start as int, end as int))
                    && start + key_bytes + 4 == value_start && start < value_start <= end <= rows.len()
            },
    {
        next_row_body!(rows, start, key_bytes)
    }

    pub open spec fn first_match(rows: Seq<u8>, key: Seq<u8>, start: int) -> Option<Seq<u8>>
        decreases rows.len() - start,
    {
        match extent(rows, start, key.len() as int) {
            Some((value_start, end)) if start < end && end <= rows.len() => {
                if rows.subrange(start, start + key.len()) =~= key {
                    Some(rows.subrange(value_start, end))
                } else {
                    first_match(rows, key, end)
                }
            }
            _ => None,
        }
    }

    pub fn lookup<'a>(rows: &'a [u8], key: &[u8]) -> (value: Option<&'a [u8]>)
        ensures value.is_none() <==> first_match(rows@, key@, 0).is_none(),
            value.is_some() ==> Some(value.unwrap()@) == first_match(rows@, key@, 0),
    {
        let mut start = 0;
        while start < rows.len()
            invariant
                start <= rows.len(),
                first_match(rows@, key@, start as int) == first_match(rows@, key@, 0),
            decreases rows.len() - start,
        {
            reveal(first_match);
            scan_row!(rows, key, start, next);
        }
        reveal(first_match);
        None
    }
}
