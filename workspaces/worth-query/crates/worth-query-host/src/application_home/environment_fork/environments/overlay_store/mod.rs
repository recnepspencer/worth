#![allow(unexpected_cfgs)]

//! What a fork's branches may become, as the fork catalog governs them.
//!
//! Plain `cargo` compiles these exact bodies without `vstd`, and
//! `tools/verus/run_verus.py check` proves them: a branch a fork governs never
//! begets a branch no fork governs, so nothing written in a fork reaches
//! production except through promotion; a governed branch changes program only
//! by a dry run its fork recorded; and a fork reopens only as what it was
//! declared.

#[macro_use]
mod macros;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

kernel_fn! {
    /// Whether a branch may be created from `source`. A governed target names
    /// the one branch it is created from and is created only while its fork is
    /// being declared; an ungoverned target is never created from a fork.
    pub fn write_delta_admitted(
        source_governed: bool,
        target_governed: bool,
        target_names_source: bool,
        fork_declared: bool,
    ) -> (admitted: bool);
    ensures {
        admitted <==> if target_governed { target_names_source && fork_declared }
            else { !source_governed },
        source_governed && !target_governed ==> !admitted,
    }
    body {
        match target_governed {
            true => target_names_source && fork_declared,
            false => !source_governed,
        }
    }
}

kernel_fn! {
    /// Whether a branch may adopt a program. Production adopts normally; a
    /// fork's working branch adopts only the target of its recorded dry run,
    /// and its origin branch never moves.
    pub fn program_adoption_admitted(
        governed: bool,
        is_origin: bool,
        published: bool,
        recorded_target: bool,
    ) -> (admitted: bool);
    ensures {
        admitted <==> !governed || (!is_origin && published && recorded_target),
        governed && is_origin ==> !admitted,
    }
    body {
        !governed || (!is_origin && published && recorded_target)
    }
}

kernel_fn! {
    /// A fork reopens only under the posture it was declared with.
    pub fn posture_admitted(recorded_sandboxed: bool, opened_sandboxed: bool) -> (admitted: bool);
    ensures { admitted <==> recorded_sandboxed == opened_sandboxed, }
    body { recorded_sandboxed == opened_sandboxed }
}
