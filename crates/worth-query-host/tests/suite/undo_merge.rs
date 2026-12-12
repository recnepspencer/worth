//! A rollback reverts the recorded result on a frozen fork, then uses
//! ordinary merge review. The target never rewinds.
use super::fixture::{config, open_on, part, principal, Cad, Edit, Part, OWNER};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, CommitId, EffectPosture, Error, Home, PrincipalStatus, RamDisk, RamMedia,
    Resolutions, Run, Session, MAIN,
};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

fn write(s: &Session<Cad>, service: EntityRef<Part>, revision: i64) -> Result<CommitId, Error> {
    s.act::<Edit, _>(Run::Fresh, service.id(), None, |w| {
        w.set(service, Part::X, revision)
    })
    .and_then(Acted::executed)
    .map(|(_, receipt)| receipt.commit().unwrap())
}

mod preparation;
type Deployment = (
    Home<Cad>,
    Session<Cad>,
    EntityRef<Part>,
    EntityRef<Part>,
    CommitId,
);

fn deployed(disk: &RamDisk) -> Deployment {
    deployed_on(open_on(RamMedia::new(disk), config()))
}

fn deployed_on(home: Home<Cad>) -> Deployment {
    principal(&home, "revoked", OWNER);
    let s = home.session(principal(&home, "ops", OWNER)).unwrap();
    let ((a, b), _) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |w| {
            Ok((
                w.insert(part("payments", 10, 0))?,
                w.insert(part("shipping", 1, 0))?,
            ))
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let source = branches.create("release").unwrap();
    branches.switch(source).unwrap();
    write(&s, a, 11).unwrap();
    branches.switch(MAIN).unwrap();
    write(&s, b, 2).unwrap();
    let merged = branches
        .merge_branch(source, &Resolutions::new(), None, None)
        .unwrap()
        .commit()
        .unwrap();
    assert_eq!(
        s.commit_log(None, 1).unwrap().records()[0].parents().len(),
        2
    );
    (home, s, a, b, merged)
}

#[test]
fn checkpointed_rollback_preserves_later_work_and_suspension_and_recovers_a_lost_reply() {
    let disk = RamDisk::new();
    let (home, s, payments, shipping, merged) = deployed(&disk);
    let actor = s.principal();
    let (revoked, status) = home.governance().find_principal(b"revoked").unwrap();
    assert_eq!(status, PrincipalStatus::Active);
    home.governance().deactivate_principal(revoked).unwrap();
    let base = write(&s, shipping, 3).unwrap();
    let proposal = s
        .branches()
        .prepare_undo_merge(merged, "rollback/payments")
        .unwrap();
    assert_eq!(s.pin().unwrap().commit(), base);
    let choices = Resolutions::new();
    let digest = s
        .branches()
        .preview_merge(proposal, &choices)
        .unwrap()
        .digest();
    home.checkpoint().unwrap();
    drop((s, home));
    let home = open_on(RamMedia::new(&disk), config());
    let s = home.session(actor).unwrap();
    let b = s.branches();
    assert_eq!(b.lookup("rollback/payments").unwrap(), proposal);
    assert_eq!(
        b.preview_merge(proposal, &choices).unwrap().digest(),
        digest
    );
    let receipt = b.undo_merge(merged, proposal, &choices, digest).unwrap();
    assert!(receipt.changed());
    assert_eq!(s.pin().unwrap().view(payments).unwrap().x, 10);
    assert_eq!(s.pin().unwrap().view(shipping).unwrap().x, 3);
    assert_eq!(
        home.governance().find_principal(b"revoked").unwrap(),
        (revoked, PrincipalStatus::Suspended)
    );
    let after = write(&s, shipping, 4).unwrap();
    drop((s, home));
    let home = open_on(RamMedia::new(&disk), config());
    let s = home.session(actor).unwrap();
    let retry = s
        .branches()
        .undo_merge(merged, proposal, &choices, digest)
        .unwrap();
    assert!(!retry.changed());
    assert_eq!(retry.commit(), receipt.commit());
    assert_eq!(s.pin().unwrap().commit(), after);
    assert_eq!(s.pin().unwrap().view(shipping).unwrap().x, 4);
    assert!(s.branches().preview_merge(proposal, &choices).is_err());
}

#[test]
fn proposal_accepts_neither_extra_edits_nor_an_ordinary_landing() {
    let (_home, s, a, b, merged) = deployed(&RamDisk::new());
    let branches = s.branches();
    let undo = branches.prepare_undo_merge(merged, "rollback").unwrap();
    let choices = Resolutions::new();
    let digest = branches.preview_merge(undo, &choices).unwrap().digest();
    branches.switch(undo).unwrap();
    assert_eq!(branches.effect_posture().unwrap(), EffectPosture::Inert);
    let log = s.commit_log(None, 1).unwrap();
    assert_eq!(log.records()[0].replayed_from(), Some(merged));
    assert_eq!(log.records()[0].parents(), &[merged]);
    let proposed = log.records()[0].commit();
    let mut ordinary = worth_merge::MergePlan::new(merged, proposed, &[merged]);
    ordinary
        .resolve(
            b"worth.relational.merge_plan.home",
            &super::fixture::HOME.to_bytes(),
        )
        .unwrap();
    assert_ne!(ordinary.digest(), digest);
    assert!(s.history().undo().is_err());
    assert_eq!(s.pin().unwrap().view(a).unwrap().x, 10);
    assert!(write(&s, b, 9).is_err());
    assert!(branches.create("copy").is_err());
    assert!(branches.revert_commit(merged).is_err());
    branches.switch(MAIN).unwrap();
    assert!(branches.cherry_pick(proposed).is_err());
    assert!(branches
        .merge_branch(undo, &choices, Some(digest), None)
        .is_err());
    assert!(branches.merge_branch(undo, &choices, None, None).is_err());
    assert!(branches
        .undo_merge(log.records()[0].commit(), undo, &choices, digest)
        .is_err());
    assert_eq!(s.pin().unwrap().commit(), merged);
    branches.undo_merge(merged, undo, &choices, digest).unwrap();
    assert_eq!(s.pin().unwrap().view(b).unwrap().x, 2);
}

#[test]
fn later_conflict_and_non_merge_or_foreign_history_create_no_proposal() {
    let (_home, s, a, _, merged) = deployed(&RamDisk::new());
    let branches = s.branches();
    let ordinary = write(&s, a, 12).unwrap();
    assert!(branches.prepare_undo_merge(merged, "rollback").is_err());
    assert!(branches.prepare_undo_merge(ordinary, "rollback").is_err());
    assert!(branches.lookup("rollback").is_err());
    assert_eq!(s.pin().unwrap().view(a).unwrap().x, 12);
    let release = branches.lookup("release").unwrap();
    branches.switch(release).unwrap();
    assert!(branches.prepare_undo_merge(merged, "elsewhere").is_err());
    assert!(branches.lookup("elsewhere").is_err());
}

#[test]
fn a_crash_after_the_fork_leaves_only_a_discardable_incomplete_branch() {
    let disk = RamDisk::new();
    let (home, s, _, _, merged) = deployed(&disk);
    let actor = s.principal();
    drop((s, home));
    let opening = open_on(RamMedia::new(&disk), config())
        .media_counters()
        .file_syncs();
    let plan = FaultPlan::crash_at(MediaOp::Sync, opening + 2, FaultEffect::CrashBefore);
    {
        let home = open_on(RamMedia::with_faults(&disk, plan), config());
        let s = home.session(actor).unwrap();
        assert!(s
            .branches()
            .prepare_undo_merge(merged, "incomplete")
            .is_err());
    }
    let home = open_on(RamMedia::new(&disk), config());
    let s = home.session(actor).unwrap();
    let branches = s.branches();
    let incomplete = branches.lookup("incomplete").unwrap();
    assert!(branches
        .preview_merge(incomplete, &Resolutions::new())
        .is_err());
    assert!(branches
        .merge_branch(incomplete, &Resolutions::new(), None, None)
        .is_err());
    branches.switch(incomplete).unwrap();
    assert_eq!(branches.effect_posture().unwrap(), EffectPosture::Inert);
    assert_eq!(s.pin().unwrap().commit(), merged);
    assert!(branches.revert_commit(merged).is_err());
    branches.switch(MAIN).unwrap();
    branches.delete("incomplete").unwrap();
    assert!(branches.lookup("incomplete").is_err());
}

#[test]
fn hidden_later_conflict_is_indistinguishable_from_no_conflict() {
    let world = |cost| {
        let (home, s, a, b, _) = deployed(&RamDisk::new());
        let branches = s.branches();
        let source = branches.create("sensitive").unwrap();
        let set_cost = |value| {
            s.act::<Edit, _>(Run::Fresh, a.id(), None, |w| w.set(a, Part::COST, value))
                .unwrap();
        };
        branches.switch(source).unwrap();
        set_cost(444);
        branches.switch(MAIN).unwrap();
        write(&s, b, 3).unwrap();
        let merged = branches
            .merge_branch(source, &Resolutions::new(), None, None)
            .unwrap()
            .commit()
            .unwrap();
        if cost != 444 {
            set_cost(cost);
        }
        let who = principal(
            &home,
            "limited",
            &[Ability::Read, Ability::Write, Ability::Merge],
        );
        let limited = home.session(who).unwrap();
        assert_eq!(
            limited.pin().unwrap().view(a).unwrap().cost,
            worth_query_host::Disclosed::Withheld
        );
        let result = limited
            .branches()
            .prepare_undo_merge(merged, "hidden")
            .unwrap_err();
        assert!(branches.lookup("hidden").is_err());
        format!("{result:?}")
    };
    assert_eq!(world(444), world(555));
}

#[test]
fn protected_target_accepts_only_the_reviewed_rollback_with_a_distinct_approval() {
    use worth_query_host::BranchProtection;
    let (home, ops, a, _, merged) = deployed(&RamDisk::new());
    let admin = home
        .session(principal(
            &home,
            "admin",
            &[Ability::Read, Ability::Protect],
        ))
        .unwrap();
    let qa = home
        .session(principal(&home, "qa", &[Ability::Read, Ability::Approve]))
        .unwrap();
    let protected = BranchProtection::open()
        .forbid_direct_writes()
        .require_distinct_approver();
    admin.branches().protect(MAIN, protected).unwrap();
    let b = ops.branches();
    assert!(b.revert_commit(merged).is_err());
    assert!(b.prepare_undo_merge(merged, "release/locked").is_err());
    assert!(b.lookup("release/locked").is_err());
    let proposal = b.prepare_undo_merge(merged, "rollback").unwrap();
    let choices = Resolutions::new();
    let digest = b.preview_merge(proposal, &choices).unwrap().digest();
    assert!(matches!(
        b.undo_merge(merged, proposal, &choices, digest),
        Err(Error::Authz(_))
    ));
    qa.branches()
        .approve_plan((MAIN, proposal), &choices, digest)
        .unwrap();
    b.undo_merge(merged, proposal, &choices, digest).unwrap();
    assert_eq!(ops.pin().unwrap().view(a).unwrap().x, 10);
    assert!(write(&ops, a, 12).is_err());
}

#[test]
fn a_merge_reachable_only_through_the_second_parent_cannot_be_reverted() {
    let (_home, s, a, b, merged) = deployed(&RamDisk::new());
    let branches = s.branches();
    let saved = branches.create("old-tip").unwrap();
    s.history().undo().unwrap();
    assert!(branches.prepare_undo_merge(merged, "redo-tip").is_err());
    write(&s, b, 42).unwrap();
    branches
        .merge_branch(saved, &Resolutions::new(), None, None)
        .unwrap();
    assert_eq!(
        s.commit_log(None, 1).unwrap().records()[0].parents()[1],
        merged
    );
    assert_eq!(s.pin().unwrap().view(a).unwrap().x, 11);
    assert!(branches.prepare_undo_merge(merged, "not-mainline").is_err());
    assert!(branches.lookup("not-mainline").is_err());
}

#[test]
fn reverting_an_insertion_removes_the_inserted_service_only() {
    let (_home, s, a, b, _) = deployed(&RamDisk::new());
    let branches = s.branches();
    let feature = branches.create("new-service").unwrap();
    branches.switch(feature).unwrap();
    let (new, _) = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |w| {
            w.insert(part("new", 1, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    write(&s, b, 7).unwrap();
    let choices = Resolutions::new();
    let merged = branches
        .merge_branch(feature, &choices, None, None)
        .unwrap()
        .commit()
        .unwrap();
    assert!(s.pin().unwrap().view(new).is_ok());
    write(&s, a, 14).unwrap();
    let proposal = branches.prepare_undo_merge(merged, "remove-new").unwrap();
    let digest = branches.preview_merge(proposal, &choices).unwrap().digest();
    branches
        .undo_merge(merged, proposal, &choices, digest)
        .unwrap();
    let pin = s.pin().unwrap();
    assert!(matches!(pin.view(new), Err(Error::NotFound(_))));
    assert_eq!(pin.view(a).unwrap().x, 14);
    assert_eq!(pin.view(b).unwrap().x, 7);
}
