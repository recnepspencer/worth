//! Compare the checksum-verified frame's basis before it can expose rows.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
macro_rules! compare_header {
    ($recorded:ident, $expected:ident, $index:ident, $step:block) => {
        verus! {
            pub fn matching_bytes($recorded: &[u8], $expected: &[u8]) -> (matched: bool)
                ensures matched <==> $recorded@ == $expected@,
            {
                if $recorded.len() != $expected.len() {
                    return false;
                }
                let mut $index = 0;
                while $index < $recorded.len()
                    invariant
                        $recorded.len() == $expected.len(),
                        $index <= $recorded.len(),
                        forall|i: int| 0 <= i < $index ==> $recorded@[i] == $expected@[i],
                    decreases $recorded.len() - $index,
                $step
                proof {
                    assert($recorded@ =~= $expected@);
                }
                true
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! compare_header {
    ($recorded:ident, $expected:ident, $index:ident, $step:block) => {
        pub(super) fn matching_bytes($recorded: &[u8], $expected: &[u8]) -> bool {
            if $recorded.len() != $expected.len() {
                return false;
            }
            let mut $index = 0;
            while $index < $recorded.len() $step
            true
        }
    };
}

compare_header!(recorded, expected, index, {
    if recorded[index] != expected[index] {
        return false;
    }
    index += 1;
});
