#![allow(unexpected_cfgs)]

//! The dry-run transition of one fork from its program to a successor.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them. The catalog records that a run
//! was prepared before its one publication, and the program the fork's branch
//! runs says whether that publication landed. Every point a process can stop at
//! therefore reads as the intact predecessor or the fully admitted successor.

#[macro_use]
mod macros;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// What a fork is, read from its dry-run record and the program it runs.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum CandidateSelection {
        /// No run was prepared, and the fork runs its own program.
        Predecessor,
        /// The run's publication landed: the fork runs the successor, dry-run only.
        Successor,
        /// The run stopped before its publication, which never happened. The
        /// fork runs its own program; its record is voided.
        VoidInterrupted,
        /// The branch runs neither program. Nothing is decided until it does.
        Unsettled,
    }

    /// A record of the run.
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum CandidateStep {
        /// A run is about to publish.
        Prepare,
        /// A prepared run is known not to have published.
        Void,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum CandidateRefusal {
        /// A run is prepared already.
        AlreadyPrepared,
        /// No run is prepared.
        NothingPrepared,
    }
}

kernel_fn! {
    /// Admit a record of the run against whether one is `pending` now.
    pub fn admit_candidate_record(pending: bool, step: CandidateStep)
        -> (admitted: Result<(), CandidateRefusal>);
    ensures {
        admitted.is_ok() <==> (step == CandidateStep::Prepare) != pending,
    }
    body {
        match (step, pending) {
            (CandidateStep::Prepare, false) | (CandidateStep::Void, true) => Ok(()),
            (CandidateStep::Prepare, true) => Err(CandidateRefusal::AlreadyPrepared),
            (CandidateStep::Void, false) => Err(CandidateRefusal::NothingPrepared),
        }
    }
}

kernel_fn! {
    /// Select what a fork is from whether a run to some target is `prepared`,
    /// and whether its branch runs that target or its own program.
    pub fn select_candidate(prepared: bool, runs_target: bool, runs_predecessor: bool)
        -> (selected: CandidateSelection);
    ensures {
        (selected == CandidateSelection::Successor) <==> prepared && runs_target,
        (selected == CandidateSelection::Predecessor) <==> !prepared && runs_predecessor,
        (selected == CandidateSelection::VoidInterrupted)
            <==> prepared && !runs_target && runs_predecessor,
        (selected == CandidateSelection::Unsettled)
            <==> !runs_predecessor && !(prepared && runs_target),
    }
    body {
        if prepared && runs_target {
            CandidateSelection::Successor
        } else if runs_predecessor {
            if prepared {
                CandidateSelection::VoidInterrupted
            } else {
                CandidateSelection::Predecessor
            }
        } else {
            CandidateSelection::Unsettled
        }
    }
}
