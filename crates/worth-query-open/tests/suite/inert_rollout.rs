//! Same-home previews bind one source and never acquire live authority.
use worth_query_ops::EffectState;
use worth_query_ops::OpsSessionExt;
mod ownership;
mod scale;
use super::branch_lifecycle_rights::insert;
use super::effects_and_schedules::{ops, ticket, OpsNotifyOp, SendEffect};
use super::fixture::{clock, config, open_on, principal, OWNER};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget, MAIN};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::EffectPosture;

#[test]
fn name_head_and_class_survive_replay_and_cold_checkpoint() {
    let disk = RamDisk::new();
    let reopen = || open_on(RamMedia::new(&disk), config());
    let home = reopen();
    let owner = principal(&home, "owner", OWNER);
    let session = home.session(owner).unwrap();
    let other = super::fixture::ram_home();
    assert!(worth_query_ops::OpsHome::new(&other)
        .fork_environment(&session, "wrong")
        .is_err());
    let before = session.branch_head().unwrap().head();
    let branch = worth_query_ops::OpsHome::new(&home)
        .fork_environment(&session, "preview")
        .unwrap();
    assert!(worth_query_ops::OpsHome::new(&home)
        .fork_environment(&session, "preview")
        .is_err());
    insert(&session, "production").unwrap();
    session.branches().switch(branch).unwrap();
    assert_eq!(session.branch_head().unwrap().head(), before);
    insert(&session, "preview").unwrap();
    let head = session.branch_head().unwrap().head();
    let nested = worth_query_ops::OpsHome::new(&home)
        .fork_environment(&session, "nested")
        .unwrap();
    assert_eq!(nested.get(), branch.get() + 1);
    assert!(session
        .revoke(
            GrantTarget::Branch(MAIN),
            worth_query_host::grant_named(b"owner@main")
        )
        .is_err());
    drop(session);
    drop(home);
    for _ in 0..2 {
        let home = reopen();
        let session = home.session(owner).unwrap();
        let branches = session.branches();
        assert_eq!(
            worth_query_ops::OpsSessionExt::branch_effect_posture(&session).unwrap(),
            EffectPosture::Live
        );
        assert_eq!(branches.lookup("nested").unwrap(), nested);
        branches.switch(nested).unwrap();
        assert_eq!(session.branch_head().unwrap().head(), head);
        assert_eq!(
            worth_query_ops::OpsSessionExt::branch_effect_posture(&session).unwrap(),
            EffectPosture::Inert
        );
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    }
}

#[test]
fn effect_only_preview_and_parent_claim_have_disjoint_custody() {
    let clock = clock();
    let (home, session, actor) = ops(&clock);
    let _row = ticket(&session);
    let target = GrantTarget::Branch(MAIN);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"delete"),
            actor,
            Rights::of(&[Ability::Delete]),
            target,
        ))
    })
    .unwrap();
    let send = || {
        session
            .observe_publication(|session| {
                session.act(SendEffect::one(OpsNotifyOp::SendOpsEffect { operation: 9 }))
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap()
            .1
            .effects()[0]
    };
    let ledger = &home;
    let parent = send();
    let driver = super::effect_dispatch::DuringCall {
        send: |call: &worth_query_ops::Dispatch<'_>| {
            assert_eq!(call.pin().effect(), parent);
            let before = worth_query_ops::OpsHome::new(ledger)
                .effect(parent)
                .unwrap();
            let branch = worth_query_ops::OpsHome::new(&home)
                .fork_environment(&session, "preview")
                .unwrap();
            session.branches().switch(branch).unwrap();
            let preview = send();
            assert_eq!(
                worth_query_ops::OpsHome::new(ledger)
                    .effect(preview)
                    .unwrap()
                    .origin(),
                branch
            );
            worth_query_ops::OpsHome::new(ledger)
                .set_effect_posture(EffectPosture::Live)
                .unwrap();
            assert!(!worth_query_ops::OpsHome::new(ledger)
                .effect(preview)
                .unwrap()
                .is_dispatchable());
            assert!(worth_query_ops::OpsHome::new(ledger)
                .due_effects(8)
                .unwrap()
                .is_empty());
            assert!(worth_query_ops::OpsHome::new(ledger)
                .effect_pin(preview, call.key())
                .is_err());
            assert!(worth_query_ops::OpsHome::new(ledger)
                .resume_probe(preview, 0)
                .is_err());
            session.branches().switch(MAIN).unwrap();
            session.branches().delete("preview").unwrap();
            assert_eq!(
                worth_query_ops::OpsHome::new(ledger)
                    .effect(preview)
                    .unwrap()
                    .state(),
                EffectState::Cancelled
            );
            assert_eq!(
                worth_query_ops::OpsHome::new(ledger)
                    .effect(parent)
                    .unwrap(),
                before
            );
            clock.advance(std::time::Duration::from_micros(1)).unwrap();
            call.renew().unwrap();
            worth_query_ops::DriverOutcome::Completed
        },
        poll: |_: &worth_query_ops::Probe<'_>| panic!("unexpected probe"),
    };
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .drive_effects(&driver, 8)
            .unwrap()
            .dispatched,
        1
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(parent)
            .unwrap()
            .state(),
        EffectState::Completed
    );
}

#[test]
fn fresh_process_recovers_a_named_inert_head() {
    use super::fixture::directory::{read, reopen};
    use worth_query_open::FsMedia;
    reopen(
        "suite::inert_rollout::fresh_process_recovers_a_named_inert_head",
        |path| {
            std::fs::create_dir(path).unwrap();
            let home = open_on(FsMedia::open(path).unwrap(), config());
            let session = home.session(principal(&home, "owner", OWNER)).unwrap();
            insert(&session, "retained").unwrap();
            worth_query_ops::OpsHome::new(&home)
                .fork_environment(&session, "preview")
                .unwrap();
            session.branch_head().unwrap().head().to_bytes().to_vec()
        },
        |path, input| {
            let home = open_on(FsMedia::open(path).unwrap(), config());
            let session = home
                .session(
                    worth_query_ops::OpsHome::new(&home)
                        .governance()
                        .find_principal(b"owner")
                        .unwrap()
                        .0,
                )
                .unwrap();
            let branches = session.branches();
            branches
                .switch(branches.lookup("preview").unwrap())
                .unwrap();
            assert_eq!(
                worth_query_ops::OpsSessionExt::branch_effect_posture(&session).unwrap(),
                EffectPosture::Inert
            );
            assert_eq!(
                session.branch_head().unwrap().head().to_bytes(),
                read(input)
            );
        },
    );
}

#[test]
fn purpose_standing_and_expiry_are_decided_at_each_fork() {
    use worth_query_decl::{PurposeId, Timestamp};
    let time = clock();
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        super::fixture::config_at(time.clone()),
    );
    let actor = super::fixture::entrant(&home, "planner");
    let purpose = PurposeId::new(12);
    let g = worth_query_ops::OpsHome::new(&home).governance();
    home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(b"preview"),
                actor,
                Rights::of(&[Ability::Fork]),
                GrantTarget::Branch(MAIN),
            )
            .for_purpose(purpose)
            .expiring_at(Timestamp::from_unix_micros(2_000_000)),
        )
    })
    .unwrap();
    let session = home.session(actor).unwrap();
    assert!(worth_query_ops::OpsHome::new(&home)
        .fork_environment(&session, "rollout")
        .is_err());
    let bound = session.with_purpose(Some(purpose));
    let branch = worth_query_ops::OpsHome::new(&home)
        .fork_environment(&bound, "rollout")
        .unwrap();
    assert_eq!(branch.get(), 1);
    bound.branches().switch(branch).unwrap();
    g.deactivate_principal(actor).unwrap();
    assert!(worth_query_ops::OpsHome::new(&home)
        .fork_environment(&bound, "nested")
        .is_err());
    home.govern(|tx| tx.set_principal(b"planner", true))
        .unwrap();
    worth_query_ops::OpsHome::new(&home)
        .fork_environment(&bound, "nested")
        .unwrap();
    time.advance(std::time::Duration::from_secs(1)).unwrap();
    assert!(worth_query_ops::OpsHome::new(&home)
        .fork_environment(&bound, "expired")
        .is_err());
}
