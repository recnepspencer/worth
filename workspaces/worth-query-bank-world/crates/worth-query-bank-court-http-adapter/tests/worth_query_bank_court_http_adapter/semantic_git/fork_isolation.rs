//! External-effect fork isolation and rewind refusal on Bank World:
//! - Sandboxed forks with `Captured` or `Blocked` outbound posture send ZERO
//!   live rail emissions across cold Directory close and reopen.
//! - Forking is gated by `AuditInstitution`; live outbound overrides remain
//!   fail-closed (`AbilityNotDeclared`).
//! - Attempting `revert_commit` on a commit that dispatched a real external
//!   wire (`NotifyEstateDeath` / `EstateDeathNotificationEffect`) is refused
//!   with `ExternalEffectCannotRewind`, leaving the head untouched across reopen.
use worth_foundational::facade::OutboundDecision;
use worth_query_bank_testkit_server::facade::support::request_scope;
use worth_query_host::facade::branches::{BranchDenial, CherryPickParent, MergeDenial, RefSpec};
use worth_query_host::facade::forks::{
    ForkAbility, ForkDenial, ForkSpec, OutboundPosture, Sandboxed,
};
use worth_query_host::facade::publication::application_aftermath::WorthQueryPublishedExternalEffectFailure::InitialDispatchEnvironmentIsolated;
use worth_query_host::facade::WorthQueryUserFacingRefusal;

use super::estate_ledger::*;

const EXTERNAL_EFFECT_CANNOT_REWIND: &str =
    "query.execution.branch_merge.external_effect_cannot_rewind";

#[test]
fn sandboxed_forks_isolate_external_wires_across_reopen() {
    on_each_medium("fork-wire-isolation", |ledger| {
        // Non-auditors cannot fork; live outbound override is fail-closed.
        for who in [TELLER, STRANGER] {
            let actor = ledger.principal(who);
            let session = ledger.bank.branch_session(&actor).unwrap();
            let denied = session
                .branches()
                .fork_environment(ForkSpec::sandbox("unauthorized"))
                .err();
            assert!(
                matches!(
                    denied,
                    Some(ForkDenial::AbilityDenied(ForkAbility::ForkEnvironment))
                ),
                "principal {who} must not fork: {denied:?}"
            );
        }
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let live_denied = session
            .branches()
            .fork_environment(
                ForkSpec::sandbox("live-denied").outbound(OutboundPosture::LiveOutboundOverride),
            )
            .err();
        assert!(
            matches!(
                live_denied,
                Some(ForkDenial::AbilityNotDeclared(
                    ForkAbility::LiveOutboundOverride
                ))
            ),
            "live outbound override must stay fail-closed: {live_denied:?}"
        );

        // 1. Captured sandbox: commits wire to the fork outbox, sends ZERO to rail.
        let captured_fork = session
            .branches()
            .fork_environment(ForkSpec::sandbox("wire-capture").outbound(OutboundPosture::Captured))
            .expect("auditor opens captured sandbox");
        let scope = request_scope();
        let captured_session = supervisor
            .fork_session(&captured_fork, &scope)
            .expect("fork session opens");
        let captured_branch = captured_session.branch();
        assert_eq!(
            ledger.notify_wire_death("wire-in-capture", Some(captured_branch)),
            Some(InitialDispatchEnvironmentIsolated(
                OutboundDecision::Capture
            ))
        );
        assert!(
            ledger.spy.dispatches().is_empty(),
            "captured sandbox must send ZERO live wires"
        );
        let kept = captured_fork
            .captured_outbound(&captured_session)
            .expect("forker inspects captured outbound");
        assert_eq!(
            kept.effects().len(),
            1,
            "captured sandbox retains the wire in its outbox"
        );
        assert!(kept.quarantined().is_empty());
        drop(captured_session);
        drop(captured_fork);

        // 2. Blocked sandbox: blocks outbound wire, sends ZERO to rail.
        let blocked_fork = session
            .branches()
            .fork_environment(ForkSpec::sandbox("wire-block").outbound(OutboundPosture::Blocked))
            .expect("auditor opens blocked sandbox");
        let blocked_session = supervisor
            .fork_session(&blocked_fork, &scope)
            .expect("blocked fork session opens");
        let blocked_branch = blocked_session.branch();
        assert_eq!(
            ledger.notify_wire_death("wire-in-block", Some(blocked_branch)),
            Some(InitialDispatchEnvironmentIsolated(OutboundDecision::Block))
        );
        assert!(
            ledger.spy.dispatches().is_empty(),
            "blocked sandbox must send ZERO live wires"
        );
        drop(blocked_session);
        drop(blocked_fork);
        drop(session);

        // 3. Cold Directory close & reopen: STILL zero live rail emissions and
        //    captured outbox persists durably.
        let ledger = ledger.reopened();
        assert!(
            ledger.spy.dispatches().is_empty(),
            "reopening must not emit sandboxed wires"
        );
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let reopened_capture = session
            .branches()
            .open_fork::<Sandboxed>("wire-capture")
            .expect("captured sandbox reopens");
        let scope = request_scope();
        let inside = supervisor
            .fork_session(&reopened_capture, &scope)
            .expect("reopened sandbox session");
        let kept_after = reopened_capture
            .captured_outbound(&inside)
            .expect("captured outbound survives reopen");
        assert_eq!(kept_after.effects().len(), 1);
        drop(inside);
        let auth = supervisor.fork_auth(&scope);
        reopened_capture
            .discard(&auth)
            .map_err(|(_, denial)| denial)
            .expect("captured sandbox discards cleanly");
        let reopened_block = session
            .branches()
            .open_fork::<Sandboxed>("wire-block")
            .expect("blocked sandbox reopens");
        reopened_block
            .discard(&auth)
            .map_err(|(_, denial)| denial)
            .expect("blocked sandbox discards cleanly");
        assert!(ledger.spy.dispatches().is_empty());
    });
}

#[test]
fn reverting_a_commit_that_dispatched_an_external_wire_is_refused_across_reopen() {
    on_each_medium("revert-wire-refused", |ledger| {
        assert_eq!(ledger.notify_wire_death("live-wire", None), None);
        assert_eq!(
            ledger.spy.dispatches().len(),
            1,
            "production branch dispatched exactly one live wire"
        );

        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let main = session.branch();
        let at = session.branches().observe(main).unwrap().revision();
        let wire_commit = session.branches().disclose_head(main).unwrap();
        let refused = session
            .branches()
            .revert_commit(
                main,
                at,
                &RefSpec::History(wire_commit.clone()),
                CherryPickParent::Single,
            )
            .unwrap_err();
        assert_external_effect_cannot_rewind(&refused);
        assert_eq!(
            session.branches().observe(main).unwrap().revision(),
            at,
            "head did not move"
        );
        drop(session);

        // Cold Directory close & reopen must continue to refuse rewinding the wire.
        let ledger = ledger.reopened();
        let supervisor = ledger.principal(SUPERVISOR);
        let session = ledger.bank.branch_session(&supervisor).unwrap();
        let main = session.branch();
        let refused_after = session
            .branches()
            .revert_commit(
                main,
                at,
                &RefSpec::History(wire_commit),
                CherryPickParent::Single,
            )
            .unwrap_err();
        assert_external_effect_cannot_rewind(&refused_after);
        assert_eq!(
            session.branches().observe(main).unwrap().revision(),
            at,
            "head remains untouched after reopen"
        );
    });
}

fn assert_external_effect_cannot_rewind(denial: &BranchDenial) {
    assert!(
        matches!(
            denial,
            BranchDenial::Merge(MergeDenial::ExternalEffectCannotRewind)
        ),
        "{denial:?}"
    );
    assert_eq!(
        denial.user_summary().code(),
        Some(EXTERNAL_EFFECT_CANNOT_REWIND)
    );
}
