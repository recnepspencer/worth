//! The isolation kernel as a conformance trace for the proved Lean model
//! (`proofs/lean/semantic_git`, `ForkIsolation`).
//!
//! Every call the kernel can be asked, with its answer. With
//! `WORTH_SEMANTIC_GIT_TRACE_DIR=<dir>` the calls are written to
//! `<dir>/fork_isolation.ndjson`, which `lake exe conformance` checks.
use std::fmt::Write as _;

use worth_foundational::facade::{
    EnvironmentIsolation, EnvironmentPosture, OutboundDecision, OutboundPosture,
};

fn isolations() -> [EnvironmentIsolation; 4] {
    [
        EnvironmentIsolation::live(),
        EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
        EnvironmentIsolation::sandboxed(OutboundPosture::Blocked),
        EnvironmentIsolation::sandboxed(OutboundPosture::LiveOutboundOverride),
    ]
}

/// Production, then every fork.
fn environments() -> impl Iterator<Item = Option<EnvironmentIsolation>> {
    std::iter::once(None).chain(isolations().map(Some))
}

fn written(isolation: Option<EnvironmentIsolation>) -> String {
    let Some(isolation) = isolation else {
        return "null".to_owned();
    };
    let posture = match isolation.posture() {
        EnvironmentPosture::Live => "live",
        EnvironmentPosture::Sandboxed => "sandboxed",
    };
    let outbound = match isolation.outbound() {
        OutboundPosture::Captured => "captured",
        OutboundPosture::Blocked => "blocked",
        OutboundPosture::LiveOutboundOverride => "live_outbound_override",
    };
    format!("[\"{posture}\",\"{outbound}\"]")
}

const fn decided(decision: OutboundDecision) -> &'static str {
    match decision {
        OutboundDecision::Dispatch => "dispatch",
        OutboundDecision::Capture => "capture",
        OutboundDecision::Block => "block",
        OutboundDecision::Quarantine => "quarantine",
    }
}

#[test]
fn only_the_environment_that_committed_an_effect_may_send_it() {
    let mut trace = String::new();
    for owning in environments() {
        for acting in 0..3_u32 {
            for owner in 0..3_u32 {
                let decision = EnvironmentIsolation::decide(&acting, &owner, owning);
                let sends = owning.is_none_or(|isolation| {
                    isolation.outbound() == OutboundPosture::LiveOutboundOverride
                });
                assert_eq!(
                    decision == OutboundDecision::Dispatch,
                    acting == owner && sends,
                );
                assert_eq!(decision == OutboundDecision::Quarantine, acting != owner);
                writeln!(
                    trace,
                    "{{\"call\":\"decide\",\"acting\":{acting},\"owner\":{owner},\
                     \"isolation\":{},\"answer\":\"{}\"}}",
                    written(owning),
                    decided(decision),
                )
                .unwrap();
            }
        }
    }
    for parent in environments() {
        for child in isolations() {
            let admitted = child.admits_under(parent);
            let sends =
                |of: EnvironmentIsolation| of.outbound() == OutboundPosture::LiveOutboundOverride;
            let live = |of: EnvironmentIsolation| of.posture() == EnvironmentPosture::Live;
            let widens = parent.is_some_and(|parent| {
                (sends(child) && !sends(parent)) || (live(child) && !live(parent))
            });
            assert_eq!(admitted, !widens, "{child:?} under {parent:?}");
            writeln!(
                trace,
                "{{\"call\":\"admits_under\",\"child\":{},\"parent\":{},\"answer\":{admitted}}}",
                written(Some(child)),
                written(parent),
            )
            .unwrap();
        }
    }
    if let Ok(directory) = std::env::var("WORTH_SEMANTIC_GIT_TRACE_DIR") {
        let path = std::path::Path::new(&directory).join("fork_isolation.ndjson");
        std::fs::write(path, trace).expect("the conformance trace is written");
    }
}
