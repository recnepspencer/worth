//! Whether a branch's own custody admits a revert: the effects a reverted
//! commit already sent.
//!
//! Callers read each fact from its owner. These bodies only decide.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Whether a branch's custody lets a pick or revert go ahead.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CustodyVerdict {
        Admitted,
        /// The commit to revert sent an external effect, which no commit takes back.
        ExternalEffectCannotRewind,
    }
}

merge_fn! {
    /// Admit reverting a commit only where it sent no external effect. What it sent
    /// is answered by a forward compensating action, never by a commit that
    /// pretends it did not happen. A pick re-applies records and sends nothing.
    pub fn check_effect_rewind(reverting: bool, sent_external_effect: bool)
        -> (verdict: CustodyVerdict);
    ensures {
        verdict == CustodyVerdict::Admitted <==> !(reverting && sent_external_effect),
        verdict != CustodyVerdict::Admitted ==>
            verdict == CustodyVerdict::ExternalEffectCannotRewind,
    }
    body {
        if reverting && sent_external_effect {
            CustodyVerdict::ExternalEffectCannotRewind
        } else {
            CustodyVerdict::Admitted
        }
    }
}
