//! Classify a fork page offset before accessing inherited or appended storage.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

macro_rules! appended_position {
    ($base_len:expr, $offset:expr) => {
        if $offset < $base_len {
            None
        } else {
            Some($offset - $base_len)
        }
    };
}

#[cfg(not(verus_keep_ghost))]
#[inline(always)]
pub(super) fn appended_position(base_len: usize, offset: usize) -> Option<usize> {
    appended_position!(base_len, offset)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub fn appended_position(base_len: usize, offset: usize) -> (position: Option<usize>)
        ensures
            position.is_none() <==> offset < base_len,
            position.is_some() ==> position.unwrap() as int + base_len as int == offset as int,
    {
        appended_position!(base_len, offset)
    }
}
