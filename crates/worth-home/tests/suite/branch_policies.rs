//! A branch policy's gates decide every movement of a governed branch's
//! ref — a commit, a merge commit, a fast-forward, an undo and a redo —
//! atomically at the spine; a refusal names the gate and its public rule. A bypass is
//! admitted only for a holder of the gate's bypass ability and recorded
//! on the commit it lands; a movement that makes no commit admits none.

use worth_authz::{
    Ability, BranchOperation, BranchPolicyId, BranchProtection, Bypass, GrantTarget, ProtectionRule,
};
use worth_home::{ForkNote, ForkPlan, ForkProtection};
use worth_id::BranchId;
use worth_relational::{
    BranchPolicyDecl, DurabilityPolicy, Error, GateReadiness, Resolutions, Sharing, MAIN,
};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{principal, SCOPE};
use super::governed::{
    act_as, as_principal, fork, govern, grant, home, item, newest, no_bad, no_bad_in_scope, schema,
    ALICE, BOB, NAME, NO_BAD, OVERRIDE, POLICY,
};

fn gated(bypass: Bypass) -> BranchPolicyDecl {
    BranchPolicyDecl::new(POLICY).gate(no_bad(bypass))
}

fn refused_by_gate<T: std::fmt::Debug>(result: Result<T, Error>) {
    assert!(
        matches!(result, Err(Error::GateRefused { gate, reason: Some("bad_label"), subject: None }) if gate == NO_BAD),
        "{result:?}"
    );
}

#[test]
fn a_refused_commit_lands_nothing_and_names_the_gate_and_rule() {
    let home = home(schema(gated(Bypass::Never), None));
    govern(&home, MAIN);
    let head = home.branch(MAIN).unwrap().head();
    refused_by_gate(home.act(MAIN, |tx| item(tx, "bad", 1)));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
    home.act(MAIN, |tx| item(tx, "good", 1)).unwrap();
}

#[test]
fn an_ungoverned_branch_is_decided_by_no_gate() {
    let home = home(schema(gated(Bypass::Never), None));
    home.act(MAIN, |tx| item(tx, "bad", 1)).unwrap();
}

#[test]
fn a_protection_naming_an_undeclared_policy_refuses_every_movement() {
    let home = home(schema(gated(Bypass::Never), None));
    let unknown = BranchProtection::open().governed_by(BranchPolicyId::new(404));
    home.set_sharing(MAIN, Sharing::Shared(unknown), None)
        .unwrap();
    let refused = home.act(MAIN, |tx| item(tx, "good", 1));
    assert!(
        matches!(refused, Err(Error::UnknownBranchPolicy(id)) if id.get() == 404),
        "{refused:?}"
    );
}

#[test]
fn a_bypass_holder_lands_past_the_gate_and_the_commit_records_the_bypass() {
    let home = home(schema(gated(Bypass::By(OVERRIDE)), None));
    let writer = [Ability::Enter, Ability::Commit];
    grant(&home, ALICE, &writer, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ALICE,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    govern(&home, MAIN);
    refused_by_gate(act_as(&home, (MAIN, ALICE), |tx| {
        item(tx, "bad", 1).map(drop)
    }));
    // The bypass is the principal's own right: another's never stands in.
    let elevated = [Ability::Custom(OVERRIDE)];
    grant(&home, ALICE + 50, &elevated, GrantTarget::Branch(MAIN));
    refused_by_gate(act_as(&home, (MAIN, ALICE), |tx| {
        item(tx, "bad", 1).map(drop)
    }));
    let holder = [Ability::Enter, Ability::Commit, Ability::Custom(OVERRIDE)];
    grant(&home, ALICE, &holder, GrantTarget::Branch(MAIN));
    act_as(&home, (MAIN, ALICE), |tx| item(tx, "bad", 1).map(drop)).unwrap();
    let account = newest(&home, MAIN);
    assert_eq!(account.bypassed, vec![NO_BAD]);
}

#[test]
fn a_gate_never_bypassable_refuses_even_a_holder_of_every_right() {
    let home = home(schema(gated(Bypass::Never), None));
    let every = [
        Ability::Enter,
        Ability::Commit,
        Ability::Custom(OVERRIDE),
        Ability::Protect,
    ];
    grant(&home, ALICE, &every, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ALICE,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    govern(&home, MAIN);
    refused_by_gate(act_as(&home, (MAIN, ALICE), |tx| {
        item(tx, "bad", 1).map(drop)
    }));
}

#[test]
fn a_fast_forward_onto_a_head_a_gate_refuses_does_not_move_the_ref() {
    let home = home(schema(gated(Bypass::By(OVERRIDE)), None));
    let merger = [Ability::Merge, Ability::Custom(OVERRIDE)];
    grant(&home, ALICE, &merger, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ALICE,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    let next = BranchId::new(1);
    let feature = fork(&home);
    grant(
        &home,
        ALICE,
        &[Ability::Enter],
        GrantTarget::Branch(feature),
    );
    assert_eq!(feature, next);
    home.act(feature, |tx| item(tx, "bad", 1)).unwrap();
    govern(&home, MAIN);
    let before = home.branch(MAIN).unwrap().head();
    let preview = home
        .preview_merge(MAIN, feature, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert!(preview.fast_forward, "the merge is a fast-forward");
    // A fast-forward makes no commit to record a bypass on: none is
    // admitted, even for a holder.
    refused_by_gate(home.merge_branch(MAIN, feature, &as_principal(ALICE), None));
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
}

#[test]
fn a_merge_commit_a_gate_refuses_is_not_landed() {
    let home = home(schema(gated(Bypass::Never), None));
    grant(&home, ALICE, &[Ability::Merge], GrantTarget::Branch(MAIN));
    grant(
        &home,
        ALICE,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    let feature = fork(&home);
    grant(
        &home,
        ALICE,
        &[Ability::Enter],
        GrantTarget::Branch(feature),
    );
    home.act(feature, |tx| item(tx, "bad", 1)).unwrap();
    home.act(MAIN, |tx| item(tx, "main", 1)).unwrap();
    govern(&home, MAIN);
    let before = home.branch(MAIN).unwrap().head();
    refused_by_gate(home.merge_branch(MAIN, feature, &as_principal(ALICE), None));
    assert_eq!(home.branch(MAIN).unwrap().head(), before);
}

#[test]
fn an_undo_onto_a_head_a_gate_refuses_does_not_move_the_ref() {
    let home = home(schema(gated(Bypass::By(OVERRIDE)), None));
    // Landed while ungoverned, then fixed by a later commit.
    let bad = home.act(MAIN, |tx| item(tx, "bad", 1)).unwrap().0;
    home.act(MAIN, |tx| tx.put(bad, NAME, vec![Value::text("fixed")]))
        .unwrap();
    govern(&home, MAIN);
    let head = home.branch(MAIN).unwrap().head();
    refused_by_gate(home.undo(&home.expected_head(MAIN).unwrap(), None));
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn a_redo_onto_a_head_a_gate_refuses_does_not_move_the_ref() {
    let home = home(schema(gated(Bypass::By(OVERRIDE)), None));
    let holder = [Ability::Enter, Ability::Commit, Ability::Custom(OVERRIDE)];
    grant(&home, ALICE, &holder, GrantTarget::Branch(MAIN));
    grant(
        &home,
        ALICE,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    govern(&home, MAIN);
    act_as(&home, (MAIN, ALICE), |tx| item(tx, "bad", 1).map(drop)).unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    let head = home.branch(MAIN).unwrap().head();
    // A redo makes no commit to record a bypass on: it re-lands the
    // bypassed head only past the gate, which refuses it.
    refused_by_gate(
        home.expected_head(MAIN)
            .and_then(|head| home.redo(&head, &head, None)),
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn an_undo_bound_to_a_principal_needs_its_direct_write() {
    let home = home(schema(gated(Bypass::Never), None));
    grant(
        &home,
        ALICE,
        &[Ability::Enter, Ability::Commit],
        GrantTarget::Branch(MAIN),
    );
    home.act(MAIN, |tx| item(tx, "good", 1)).unwrap();
    let refused = home.undo(&home.expected_head(MAIN).unwrap(), Some(principal(ALICE)));
    assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    grant(
        &home,
        ALICE,
        &[Ability::Read, Ability::Write],
        GrantTarget::Scope(SCOPE),
    );
    home.act(MAIN, |tx| item(tx, "other", 1)).unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), Some(principal(ALICE)))
        .unwrap();
}

#[test]
fn readiness_reports_a_gate_verdict_only_to_a_reader_of_all_it_decides() {
    let policy = BranchPolicyDecl::new(POLICY).gate(no_bad_in_scope());
    let home = home(schema(policy, None));
    grant(&home, ALICE, &[Ability::Enter], GrantTarget::Branch(MAIN));
    grant(&home, ALICE, &[Ability::Read], GrantTarget::Scope(SCOPE));
    grant(&home, BOB, &[Ability::Enter], GrantTarget::Branch(MAIN));
    let feature = fork(&home);
    home.act(feature, |tx| item(tx, "good", 1)).unwrap();
    govern(&home, MAIN);
    let gates = |who: u64| {
        let review = home
            .ref_transaction(MAIN, principal(who).into())
            .review_merge(
                feature,
                &Resolutions::new(),
                principal(who),
                &Default::default(),
                &unbounded_work(),
            );
        review.unwrap().1.gates
    };
    assert_eq!(gates(ALICE), vec![(NO_BAD, GateReadiness::Pass)]);
    assert_eq!(gates(BOB), vec![(NO_BAD, GateReadiness::Unknown)]);
    home.act(feature, |tx| item(tx, "bad", 1)).unwrap();
    assert_eq!(gates(ALICE), vec![(NO_BAD, GateReadiness::Fail)]);
    assert_eq!(gates(BOB), vec![(NO_BAD, GateReadiness::Unknown)]);
}

#[test]
fn a_history_line_of_a_governed_branch_is_governed_by_the_same_policy_yet_deletable() {
    let home = home(schema(gated(Bypass::Never), None));
    let protection = BranchProtection::open()
        .governed_by(POLICY)
        .forbid_merge_into()
        .forbid_delete();
    home.set_sharing(MAIN, Sharing::Shared(protection), None)
        .unwrap();
    let plan = ForkPlan {
        protection: ForkProtection::HistoryLine,
        ..ForkPlan::from(DurabilityPolicy::PowerLossDurable)
    };
    let line = home.fork(MAIN, plan, ForkNote::None).unwrap();
    assert_eq!(
        home.protection(line).unwrap(),
        protection.without(ProtectionRule::Forbid(BranchOperation::Delete))
    );
    refused_by_gate(home.act(line, |tx| item(tx, "bad", 1)));
    home.delete_branch(line, None, worth_home::DeleteNote::None)
        .unwrap();
}

#[test]
fn only_nonempty_declared_gate_reasons_reach_commit_and_rewind_refusals() {
    use worth_relational::{GateDecl, GateRefusal, InvariantScope};
    for (tag, expected) in [("private", None), ("", None), ("public", Some("public"))] {
        let gate = GateDecl::new(
            (NO_BAD, super::fixture::NODE),
            &[NAME],
            |_| Ok(InvariantScope::Table),
            move |_, _, _, _| {
                Err(GateRefusal {
                    reason: Some(tag),
                    ..Default::default()
                })
            },
        )
        .reasons(&["public", ""]);
        let home = home(schema(BranchPolicyDecl::new(POLICY).gate(gate), None));
        home.act(MAIN, |tx| item(tx, "first", 1)).unwrap();
        govern(&home, MAIN);
        let commit = home.act(MAIN, |tx| item(tx, "next", 2)).unwrap_err();
        let rewind = home
            .undo(&home.expected_head(MAIN).unwrap(), None)
            .unwrap_err();
        for error in [commit, rewind] {
            assert_eq!(error.spec().gate_reason, expected);
            assert_eq!(
                error,
                Error::GateRefused {
                    gate: NO_BAD,
                    reason: expected,
                    subject: None
                }
            );
        }
    }
}
