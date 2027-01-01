use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::GateReadiness;
use worth_query_ops::OpsReadinessExt;
use worth_query_ops::{OpsConflictReviewExt, OpsGovernanceWriteExt, OpsSessionBranchesExt};

#[test]
fn branch_actions_count_the_entire_range_and_spend_once() {
    let r = Release::new();
    let b = r.actor.branches();
    let target = b.create("work").unwrap();
    b.switch(target).unwrap();
    // A fork inherits main's required approval group.
    let anchor = r.rows[2];
    let plan = r
        .actor
        .branches()
        .governed(r.intent.clone(), None)
        .review_action(r.source, Sign::simple(anchor, 3))
        .unwrap();
    let vote = |s: &Session<Program>| s.branches().approve(plan.proposal()).unwrap();
    for s in &r.writers {
        vote(s);
    }
    vote(&r.second);
    let status = || {
        let status = r
            .actor
            .branches()
            .approval_readiness(plan.proposal())
            .unwrap();
        assert!(status.details().require_fresh_auth);
        assert_eq!(status.details().approvals.len(), 2);
        status.details().approvals.last().unwrap().1.clone()
    };
    assert_eq!(status().verdict, GateReadiness::Fail);
    assert_eq!(
        status()
            .discarded
            .iter()
            .filter(|(_, why)| *why == ApprovalDiscard::AuthorCannotApprove)
            .count(),
        2
    );
    vote(&r.reviewer);
    assert_eq!(status().verdict, GateReadiness::Pass, "{:?}", status());
    let proof = issuer()
        .issue(
            &31,
            r.actor.principal(),
            plan.proposal().intent(),
            [
                GrantTarget::Branch(target),
                GrantTarget::Entity(anchor.id()),
            ],
        )
        .unwrap();
    let execute = |proof| {
        let request = Run::approved(&plan);
        r.actor
            .act(match proof {
                Some(proof) => request.with_proof(proof),
                None => request,
            })
            .and_then(Acted::executed)
    };
    assert!(execute(None).is_err());
    execute(Some(&proof)).unwrap();
    assert_eq!(r.actor.pin().unwrap().row(anchor).unwrap().amount, 3);
    let again = issuer()
        .issue(
            &32,
            r.actor.principal(),
            plan.proposal().intent(),
            [
                GrantTarget::Branch(target),
                GrantTarget::Entity(anchor.id()),
            ],
        )
        .unwrap();
    assert!(matches!(execute(Some(&again)),Err(ref __e) if __e.code() == "REL_ACTION_PLAN_SPENT"));
    assert!(!status().met());
}

#[test]
fn installed_step_up_applies_to_fast_forward_and_stationary_publication() {
    let r = Release::new();
    let b = r.actor.branches();
    let target = b.create("secure").unwrap();
    b.switch(target).unwrap();
    let review = b
        .review(worth_query_host::ReviewTarget::Merge(r.source))
        .unwrap();
    assert!(review.fast_forward());
    assert!(review.readiness().unwrap().details().require_fresh_auth);
    let proof = |nonce, plan: &ApprovalProposal| {
        issuer()
            .issue(
                &nonce,
                r.actor.principal(),
                plan.intent(),
                [GrantTarget::Branch(target)],
            )
            .unwrap()
    };
    let merge = |auth| {
        r.actor
            .branches()
            .governed(Default::default(), auth)
            .merge_branch(r.source, Some(review.digest().unwrap()), None)
    };
    assert!(merge(None).is_err());
    let valid = proof(51, review.proposal().unwrap());
    merge(Some(&valid)).unwrap();
    let refs = |auth| {
        r.actor
            .branches()
            .governed(Default::default(), auth)
            .ref_transaction()
            .unwrap()
            .tag(3, None, worth_query_ops::RefOrigin::BranchHead)
    };
    let (plan, ready) = refs(None).preview_publication().unwrap();
    assert!(ready.details().require_fresh_auth);
    let publish = |auth| refs(auth).publish(Some(plan.digest()));
    assert!(publish(None).is_err());
    let spent = proof(51, &plan);
    assert!(publish(Some(&spent)).is_err());
    assert_eq!(b.tag(target, 3).unwrap(), None);
    let valid = proof(52, &plan);
    publish(Some(&valid)).unwrap();
    assert_eq!(
        b.tag(target, 3).unwrap(),
        Some(r.actor.pin().unwrap().commit())
    );
}

#[test]
fn installed_rules_and_direct_write_protection_also_hold_without_a_merge() {
    let r = Release::new();
    let b = r.actor.branches().governed(r.intent.clone(), None);
    let pin = || {
        b.ref_transaction()
            .unwrap()
            .pin("published", worth_query_ops::RefOrigin::BranchHead)
    };
    let (plan, ready) = pin().preview_publication().unwrap();
    assert_eq!(ready.details().approvals.len(), 2);
    r.second.branches().approve(&plan).unwrap();
    let proof = r.proof(r.actor.principal(), plan.intent());
    let door = r.actor.branches().governed(r.intent.clone(), Some(&proof));
    let publish = || {
        door.ref_transaction()
            .unwrap()
            .pin("published", worth_query_ops::RefOrigin::BranchHead)
            .publish(Some(plan.digest()))
    };
    assert!(publish().is_err());
    r.reviewer.branches().approve(&plan).unwrap();
    publish().unwrap();
    assert!(door.lookup("published").is_ok());
    let tag = || {
        door.ref_transaction()
            .unwrap()
            .tag(1, None, worth_query_ops::RefOrigin::BranchHead)
    };
    let (plan, _) = tag().preview_publication().unwrap();
    for s in [&r.reviewer, &r.second] {
        s.branches().approve(&plan).unwrap();
    }
    assert!(
        matches!(tag().publish(Some(plan.digest())),Err(ref __e) if __e.code() == "AUTHZ_DIRECT_WRITE_FORBIDDEN")
    );
    assert_eq!(b.tag(MAIN, 1).unwrap(), None);
}

#[test]
fn a_long_linear_contribution_certifies_the_publisher_and_can_land() {
    let r = Release::new();
    for i in 2..1030 {
        change(&r.writers[0], r.rows[0], i);
    }
    let plan = r.approved();
    let preview = r.refs(None).review(r.source).unwrap();
    assert!(preview.readiness().unwrap().details().independent_publisher);
    assert!(preview
        .readiness()
        .unwrap()
        .details()
        .approvals
        .iter()
        .all(|(_, p)| p.met()));
    let proof = r.proof(r.actor.principal(), plan.intent());
    r.land(plan.digest(), Some(&proof)).unwrap();
}

#[test]
fn linked_publisher_is_a_contributor_even_through_another_account() {
    let r = Release::new();
    let independent = || {
        r.actor
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(r.source))
            .unwrap()
            .readiness()
            .unwrap()
            .details()
            .independent_publisher
    };
    assert!(independent());
    r.home
        .govern(|tx| tx.link_principals(r.actor.principal(), r.writers[1].principal()))
        .unwrap();
    assert!(!independent());
}

#[test]
fn replay_and_multiple_parents_cannot_certify_a_linear_contribution() {
    for replay in [false, true] {
        let r = Release::new();
        let writer = &r.writers[0];
        let b = writer.branches();
        let side = b.create("side").unwrap();
        b.switch(side).unwrap();
        change(writer, r.rows[2], 5);
        let tip = writer.pin().unwrap().commit();
        b.switch(r.source).unwrap();
        change(writer, r.rows[0], 6);
        if replay {
            b.cherry_pick(tip).unwrap();
        } else {
            b.merge_branch(side, None, None).unwrap();
        }
        assert!(
            !r.actor
                .branches()
                .review(worth_query_host::ReviewTarget::Merge(r.source))
                .unwrap()
                .readiness()
                .unwrap()
                .details()
                .independent_publisher
        );
    }
}

#[test]
fn moving_the_source_inside_an_approved_action_aborts_its_writes() {
    let r = Release::new();
    let target = r.actor.branches().create("work").unwrap();
    r.actor.branches().switch(target).unwrap();
    let anchor = r.rows[2];
    let plan = r
        .actor
        .branches()
        .governed(r.intent.clone(), None)
        .review_action(
            r.source,
            Sign {
                anchor,
                value: 9,
                extra: worth_query_decl::BoundedVec::new(Vec::new()).unwrap(),
                pause: true,
            },
        )
        .unwrap();
    for signer in [&r.reviewer, &r.second] {
        signer.branches().approve(plan.proposal()).unwrap();
    }
    let proof = issuer()
        .issue(
            &71,
            r.actor.principal(),
            plan.proposal().intent(),
            [
                GrantTarget::Branch(target),
                GrantTarget::Entity(anchor.id()),
            ],
        )
        .unwrap();
    let result = std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            r.actor
                .act(Run::approved(&plan).with_proof(&proof))
                .and_then(Acted::executed)
        });
        r.hooks.sign_pause.wait_entered();
        change(&r.writers[0], r.rows[0], 4);
        r.hooks.sign_pause.release();
        running.join().unwrap()
    });
    assert!(matches!(result,Err(ref __e) if __e.code() == "REL_MERGE_PLAN_CHANGED"));
    assert_eq!(r.actor.pin().unwrap().row(anchor).unwrap().amount, 0);
}

#[test]
fn staged_approved_preview_refuses_after_vote_withdrawal_or_expired_approver() {
    use worth_query_decl::Rights;
    use worth_query_host::{Grant, Proposal};
    enum Disruption {
        WithdrawVote,
        WithdrawApproverAuthority,
        DeactivateApprover,
        ExpireStepUp,
    }
    for disruption in [
        Disruption::WithdrawVote,
        Disruption::WithdrawApproverAuthority,
        Disruption::DeactivateApprover,
        Disruption::ExpireStepUp,
    ] {
        let r = Release::new();
        let target = r.actor.branches().create("staged-work").unwrap();
        r.actor.branches().switch(target).unwrap();
        let anchor = r.rows[2];
        let plan = r
            .actor
            .branches()
            .governed(r.intent.clone(), None)
            .review_action(r.source, Sign::simple(anchor, 42))
            .unwrap();
        for signer in [&r.reviewer, &r.second] {
            signer.branches().approve(plan.proposal()).unwrap();
        }
        let proof = issuer()
            .issue(
                &91,
                r.actor.principal(),
                plan.proposal().intent(),
                [
                    GrantTarget::Branch(target),
                    GrantTarget::Entity(anchor.id()),
                ],
            )
            .unwrap();
        let prepared = r
            .actor
            .with_run(Run::approved(&plan).with_proof(&proof), |_, preview| {
                Ok(preview.row(anchor)?.amount)
            })
            .unwrap();
        let Proposal::Settled(seen, staged) = prepared else {
            panic!("expected settled preview");
        };
        assert_eq!(seen, 42);
        let (expected_publish_code, expected_retry_code) = match disruption {
            Disruption::WithdrawVote => {
                // Approving a different plan for the same subject replaces (withdraws)
                // `second`'s vote on `plan`.
                let replacement = r
                    .actor
                    .branches()
                    .governed(r.intent.clone(), None)
                    .review_action(r.source, Sign::simple(anchor, 99))
                    .unwrap();
                r.second.branches().approve(replacement.proposal()).unwrap();
                ("REL_CONFLICT_READ_SET", "AUTHZ_QUORUM_UNMET")
            }
            Disruption::WithdrawApproverAuthority => {
                r.home
                    .govern(|tx| {
                        tx.grant(&Grant::deny(
                            worth_query_host::grant_named(b"withdraw-approver"),
                            r.second.principal(),
                            Rights::of(&[Ability::Approve]),
                            GrantTarget::Branch(target),
                        ))
                    })
                    .unwrap();
                ("REL_CONFLICT_READ_SET", "AUTHZ_QUORUM_UNMET")
            }
            Disruption::DeactivateApprover => {
                r.home
                    .govern(|tx| tx.set_principal(b"second", false))
                    .unwrap();
                ("REL_CONFLICT_READ_SET", "AUTHZ_QUORUM_UNMET")
            }
            Disruption::ExpireStepUp => {
                r.time.advance(Duration::from_secs(120)).unwrap();
                ("HOST_RELEASE_UNAVAILABLE", "HOST_STEP_UP_REQUIRED")
            }
        };
        let err = staged.publish().and_then(Acted::executed).unwrap_err();
        assert_eq!(
            err.code(),
            expected_publish_code,
            "unexpected publish refusal: {err:?}"
        );
        let retry_err = r
            .actor
            .act(Run::approved(&plan).with_proof(&proof))
            .unwrap_err();
        assert_eq!(
            retry_err.code(),
            expected_retry_code,
            "unexpected post-disruption act refusal: {retry_err:?}"
        );
        assert_eq!(r.actor.pin().unwrap().row(anchor).unwrap().amount, 0);
    }
}
