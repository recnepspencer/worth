//! What a branch's own custody admits of a merge, a pick or a revert: the program
//! each side runs, the inbound-capable dispatches still awaiting completion on
//! the source, and the effects a reverted commit already sent.
//!
//! Callers read each fact from its owner. These bodies only decide.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// The program one side runs: whether its Home rosters programs, and which
    /// program at which revision, ranked so two sides share a rank exactly when
    /// they run the same one.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct ProgramEpoch {
        pub rostered: bool,
        pub rank: u64,
    }

    /// Whether a branch's custody lets a merge, pick or revert go ahead.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CustodyVerdict {
        Admitted,
        /// The two sides run different programs, or different revisions of one.
        ProgramVersionMismatch,
        /// The source has an inbound-capable dispatch awaiting its completion.
        ExternalDispatchUnsettled,
        /// The commit to revert sent an external effect, which no commit takes back.
        ExternalEffectCannotRewind,
        /// A participating branch must settle its Query work.
        ObligationUnsettled,
        AftermathUnsettled,
        AftermathCannotRewind,
    }
}

merge_fn! {
    /// Admit two sides that run one program at one revision. A Home that rosters
    /// no programs runs none on either side.
    pub fn check_program_epoch(target: ProgramEpoch, source: ProgramEpoch)
        -> (verdict: CustodyVerdict);
    ensures {
        verdict == CustodyVerdict::Admitted <==>
            target.rostered == source.rostered
                && (target.rostered ==> target.rank == source.rank),
        verdict != CustodyVerdict::Admitted ==> verdict == CustodyVerdict::ProgramVersionMismatch,
    }
    body {
        if target.rostered != source.rostered
            || (target.rostered && target.rank != source.rank)
        {
            CustodyVerdict::ProgramVersionMismatch
        } else {
            CustodyVerdict::Admitted
        }
    }
}

merge_fn! {
    /// Admit a source with no inbound-capable dispatch awaiting its completion.
    /// Its application records would otherwise reach the target while what they
    /// sent is unsettled where it was sent from.
    pub fn check_outbound_dispatch_settled(in_flight: bool) -> (verdict: CustodyVerdict);
    ensures {
        verdict == CustodyVerdict::Admitted <==> !in_flight,
        verdict != CustodyVerdict::Admitted ==>
            verdict == CustodyVerdict::ExternalDispatchUnsettled,
    }
    body {
        if in_flight {
            CustodyVerdict::ExternalDispatchUnsettled
        } else {
            CustodyVerdict::Admitted
        }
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

merge_fn! {
    /// Admit only branches that have settled their Query work locally.
    pub fn check_obligation_participant(target_open: bool, source_open: bool) -> (verdict: CustodyVerdict);
    ensures {
        verdict == CustodyVerdict::Admitted <==> !(target_open || source_open),
        verdict != CustodyVerdict::Admitted ==> verdict == CustodyVerdict::ObligationUnsettled,
    }
    body {
        if target_open || source_open {
            CustodyVerdict::ObligationUnsettled
        } else {
            CustodyVerdict::Admitted
        }
    }
}

merge_fn! {
    /// A branch transfer can proceed once both participants settle recovery.
    pub fn check_aftermath_settled(target_open: bool, source_open: bool) -> (verdict: CustodyVerdict);
    ensures {
        verdict == CustodyVerdict::Admitted <==> !(target_open || source_open),
        verdict != CustodyVerdict::Admitted ==> verdict == CustodyVerdict::AftermathUnsettled,
    }
    body {
        if target_open || source_open {
            CustodyVerdict::AftermathUnsettled
        } else {
            CustodyVerdict::Admitted
        }
    }
}

merge_fn! {
    /// Committed aftermath progresses only through its owning forward actions.
    pub fn check_aftermath_rewind(reverting: bool, committed: bool) -> (verdict: CustodyVerdict);
    ensures {
        verdict == CustodyVerdict::Admitted <==> !(reverting && committed),
        verdict != CustodyVerdict::Admitted ==> verdict == CustodyVerdict::AftermathCannotRewind,
    }
    body {
        if reverting && committed {
            CustodyVerdict::AftermathCannotRewind
        } else {
            CustodyVerdict::Admitted
        }
    }
}
