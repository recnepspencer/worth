//! The payload extent following a nonempty overlay row header.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

macro_rules! checked_row_end {
    ($remaining:expr, $header:expr, $value:expr) => {
        match $header.checked_add($value) {
            Some(end) if $header != 0 && end <= $remaining => Some(end),
            _ => None,
        }
    };
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn row_end(remaining: usize, header: usize, value: usize) -> Option<usize> {
    checked_row_end!(remaining, header, value)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub fn row_end(remaining: usize, header: usize, value: usize) -> (end: Option<usize>)
        ensures
            end.is_some() <==> header > 0 && header as int + value as int <= remaining as int,
            end.is_some() ==> {
                let end = end.unwrap();
                header <= end && 0 < end <= remaining
                    && end as int == header as int + value as int
                    && remaining as int - (end as int) < remaining as int
            },
    {
        checked_row_end!(remaining, header, value)
    }
}
