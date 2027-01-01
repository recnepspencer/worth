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

verus_loop_fn! {
    fn equal(left: &[u8; 32], right: &[u8; 32]) -> (ok: bool);
    ensures { ok <==> left@ =~= right@, }
    init { let mut i = 0_usize; }
    while (i < 32)
    invariant { i <= 32, forall|k:int| 0 <= k < i ==> left@[k] == right@[k], }
    decreases { 32 - i }
    step {
        let (Some(a), Some(b)) = (left.as_slice().get(i), right.as_slice().get(i)) else { return false };
        if *a != *b { return false; }
        i += 1;
    }
    after { true }
}

// Only the commitments present on this path participate. The compiled check
// ties a keyed publication, its preview and any evidence to the same digest.
// No assumption about hash injectivity is needed for this agreement.
verus_fn! {
    pub fn plan_agrees(preview: [u8; 32], step_up: Option<[u8; 32]>, approval: Option<[u8; 32]>, commit: [u8; 32]) -> (ok: bool);
    ensures {
        ok <==> preview@ == commit@
            && (step_up.is_some() ==> step_up.unwrap()@ == commit@)
            && (approval.is_some() ==> approval.unwrap()@ == commit@),
        ok && step_up.is_some() && approval.is_some() ==> step_up.unwrap()@ == approval.unwrap()@,
    }
    body {
        let authenticated = match step_up {
            Some(proof) => equal(&preview, &proof),
            None => true,
        };
        let approved = match approval {
            Some(vote) => equal(&preview, &vote),
            None => true,
        };
        authenticated && approved && equal(&preview, &commit)
    }
}
