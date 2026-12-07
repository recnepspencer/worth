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

fn isolations() -> [EnvironmentIsolation; 6] {
    [
        EnvironmentIsolation::live(),
        EnvironmentIsolation::live().scoped(),
        EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
        EnvironmentIsolation::sandboxed(OutboundPosture::Blocked),
        EnvironmentIsolation::sandboxed(OutboundPosture::LiveOutboundOverride),
        EnvironmentIsolation::sandboxed(OutboundPosture::Scoped),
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
        OutboundPosture::Scoped => "scoped",
    };
    format!("[\"{posture}\",\"{outbound}\"]")
}

const fn decided(decision: OutboundDecision) -> &'static str {
    match decision {
        OutboundDecision::Dispatch => "dispatch",
        OutboundDecision::Capture => "capture",
        OutboundDecision::Block => "block",
        OutboundDecision::Quarantine => "quarantine",
        OutboundDecision::EffectQuarantinedByForkPolicy => "quarantined_by_fork_policy",
    }
}

fn outbound(isolation: Option<EnvironmentIsolation>) -> Option<OutboundPosture> {
    isolation.map(EnvironmentIsolation::outbound)
}

#[test]
fn only_the_environment_that_committed_an_effect_may_send_it() {
    let mut trace = String::new();
    for owning in environments() {
        for admitted in [false, true] {
            for acting in 0..3_u32 {
                for owner in 0..3_u32 {
                    let decision = EnvironmentIsolation::decide(&acting, &owner, owning, admitted);
                    let sends = match outbound(owning) {
                        None | Some(OutboundPosture::LiveOutboundOverride) => true,
                        Some(OutboundPosture::Scoped) => admitted,
                        Some(_) => false,
                    };
                    assert_eq!(
                        decision == OutboundDecision::Dispatch,
                        acting == owner && sends,
                    );
                    assert_eq!(decision == OutboundDecision::Quarantine, acting != owner);
                    assert_eq!(
                        decision == OutboundDecision::EffectQuarantinedByForkPolicy,
                        acting == owner
                            && outbound(owning) == Some(OutboundPosture::Scoped)
                            && !admitted,
                    );
                    writeln!(
                        trace,
                        "{{\"call\":\"decide\",\"acting\":{acting},\"owner\":{owner},\
                         \"isolation\":{},\"admitted\":{admitted},\"answer\":\"{}\"}}",
                        written(owning),
                        decided(decision),
                    )
                    .unwrap();
                }
            }
        }
    }
    for parent in environments() {
        for child in isolations() {
            let admitted = child.admits_under(parent);
            let unscoped =
                |of: EnvironmentIsolation| of.outbound() == OutboundPosture::LiveOutboundOverride;
            let reaches = |of: EnvironmentIsolation| {
                matches!(
                    of.outbound(),
                    OutboundPosture::LiveOutboundOverride | OutboundPosture::Scoped
                )
            };
            let live = |of: EnvironmentIsolation| of.posture() == EnvironmentPosture::Live;
            let widens = parent.is_some_and(|parent| {
                (reaches(child) && !unscoped(parent)) || (live(child) && !live(parent))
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
