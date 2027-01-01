//! One preimage for preview, step-up, approval and publication. Hashing and
//! canonical encoding are outside the kernel. Each optional digest is tagged
//! before framing so the absent and present cases occupy distinct domains.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_fn! {
    pub fn plan_frames(program: [u8; 32], action: [u8; 32], bound_subject: [u8; 32], payload_digest: [u8; 32], base_head: [u8; 32], reviewed_read_digest: [u8; 32]) -> (parts: Vec<[u8; 32]>);
    ensures { parts@ == seq![program, action, bound_subject, payload_digest, base_head, reviewed_read_digest], }
    body {
        vec![program, action, bound_subject, payload_digest, base_head, reviewed_read_digest]
    }
}
