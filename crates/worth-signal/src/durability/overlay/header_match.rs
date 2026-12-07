//! Compare the checksum-verified frame's basis before it can expose rows.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::{prelude::*, slice::slice_subrange};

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

macro_rules! header_payload {
    ($frame:ident, $basis:ident) => {
        if $frame.len() >= $basis.len()
            && matching_bytes(slice_subrange($frame, 0, $basis.len()), $basis)
        {
            Some(slice_subrange($frame, $basis.len(), $frame.len()))
        } else {
            None
        }
    };
}

#[cfg(not(verus_keep_ghost))]
fn slice_subrange(bytes: &[u8], start: usize, end: usize) -> &[u8] {
    &bytes[start..end]
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn matching_payload<'a>(frame: &'a [u8], basis: &[u8]) -> Option<&'a [u8]> {
    header_payload!(frame, basis)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub fn matching_payload<'a>(frame: &'a [u8], basis: &[u8]) -> (payload: Option<&'a [u8]>)
        ensures
            payload.is_some() <==>
                frame@.len() >= basis@.len() && frame@.take(basis@.len() as int) =~= basis@,
            payload.is_some() ==> payload.unwrap()@ =~= frame@.skip(basis@.len() as int),
    {
        header_payload!(frame, basis)
    }
}

macro_rules! readmit_header_body {
    ($checked_payload:ident, $basis:ident, $scope:ident) => {{
        let Some(payload) = $checked_payload else {
            return None;
        };
        let Some(scoped) = matching_payload(payload, $basis) else {
            return None;
        };
        matching_payload(scoped, $scope)
    }};
}

/// Expose rows only after framing accepts the payload and both headers match.
#[cfg(not(verus_keep_ghost))]
pub(super) fn readmit_header<'a>(
    checked_payload: Option<&'a [u8]>,
    basis: &[u8],
    scope: &[u8],
) -> Option<&'a [u8]> {
    readmit_header_body!(checked_payload, basis, scope)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub fn readmit_header<'a>(
        checked_payload: Option<&'a [u8]>,
        basis: &[u8],
        scope: &[u8],
    ) -> (rows: Option<&'a [u8]>)
        ensures
            rows.is_some() <==> match checked_payload {
                None => false,
                Some(payload) => {
                    let frame = payload@;
                    let suffix = frame.skip(basis@.len() as int);
                    frame.len() >= basis@.len()
                        && frame.take(basis@.len() as int) =~= basis@
                        && suffix.len() >= scope@.len()
                        && suffix.take(scope@.len() as int) =~= scope@
                },
            },
            rows.is_some() ==> rows.unwrap()@ =~=
                checked_payload.unwrap()@.skip(basis@.len() as int).skip(scope@.len() as int),
    {
        readmit_header_body!(checked_payload, basis, scope)
    }
}
