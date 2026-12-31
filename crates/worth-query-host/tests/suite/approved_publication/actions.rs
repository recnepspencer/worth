use super::*;
use worth_query_decl::RefOrigin::BranchHead;
use worth_query_host::GateReadiness;
use worth_query_host::SnapshotRead;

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
        .plan_branch_action(r.source, anchor, Sign { value: 3 }, &r.intent)
        .unwrap();
    let vote = |s: &Session<Program>| s.approve(&plan).unwrap();
    for s in &r.writers {
        vote(s);
    }
    vote(&r.second);
    let status = || {
        let mut status = r.actor.approval_readiness(plan.proposal()).unwrap();
        assert!(status.require_fresh_auth);
        assert_eq!(status.approvals.len(), 2);
        status.approvals.pop().unwrap().1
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
        r.actor
            .act(
                {
                    let request = Run::approved(&plan);
                    match proof {
                        Some(proof) => request.with_proof(proof),
                        None => request,
                    }
                },
                |w, input| w.set(anchor, Entry::AMOUNT, input.value),
            )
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
    assert!(
        matches!(execute(Some(&again)),Err(Error::Relational(e)) if matches!(*e,worth_relational::Error::ActionPlanSpent))
    );
    assert!(!status().met());
}

#[test]
fn installed_step_up_applies_to_fast_forward_and_stationary_publication() {
    let r = Release::new();
    let b = r.actor.branches();
    let target = b.create("secure").unwrap();
    b.switch(target).unwrap();
    let review = b.review(r.source).unwrap();
    assert!(review.fast_forward());
    assert!(review.readiness().require_fresh_auth);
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
            .merge_branch(r.source, Some(review.digest()), None)
    };
    assert!(merge(None).is_err());
    let valid = proof(51, review.proposal());
    merge(Some(&valid)).unwrap();
    let refs = |auth| {
        r.actor
            .branches()
            .governed(Default::default(), auth)
            .ref_transaction()
            .unwrap()
            .tag(3, None, BranchHead)
    };
    let (plan, ready) = refs(None).preview_publication().unwrap();
    assert!(ready.require_fresh_auth);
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
    let pin = || b.ref_transaction().unwrap().pin("published", BranchHead);
    let (plan, ready) = pin().preview_publication().unwrap();
    assert_eq!(ready.approvals.len(), 2);
    r.second.branches().approve(&plan).unwrap();
    let proof = r.proof(r.actor.principal(), plan.intent());
    let door = r.actor.branches().governed(r.intent.clone(), Some(&proof));
    let publish = || {
        door.ref_transaction()
            .unwrap()
            .pin("published", BranchHead)
            .publish(Some(plan.digest()))
    };
    assert!(publish().is_err());
    r.reviewer.branches().approve(&plan).unwrap();
    publish().unwrap();
    assert!(door.lookup("published").is_ok());
    let tag = || door.ref_transaction().unwrap().tag(1, None, BranchHead);
    let (plan, _) = tag().preview_publication().unwrap();
    for s in [&r.reviewer, &r.second] {
        s.branches().approve(&plan).unwrap();
    }
    assert!(
        matches!(tag().publish(Some(plan.digest())),Err(Error::Authz(e)) if matches!(*e,worth_authz::Error::DirectWriteForbidden{..}))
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
    assert!(preview.readiness().independent_publisher);
    assert!(preview.readiness().approvals.iter().all(|(_, p)| p.met()));
    let proof = r.proof(r.actor.principal(), plan.intent());
    r.land(plan.digest(), Some(&proof)).unwrap();
}

#[test]
fn linked_publisher_is_a_contributor_even_through_another_account() {
    let r = Release::new();
    let independent = || {
        r.actor
            .branches()
            .review(r.source)
            .unwrap()
            .readiness()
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
                .review(r.source)
                .unwrap()
                .readiness()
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
        .plan_branch_action(r.source, anchor, Sign { value: 9 }, &r.intent)
        .unwrap();
    for signer in [&r.reviewer, &r.second] {
        signer.approve(&plan).unwrap();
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
    let result = r
        .actor
        .act(Run::approved(&plan).with_proof(&proof), |draft, input| {
            change(&r.writers[0], r.rows[0], 4);
            draft.set(anchor, Entry::AMOUNT, input.value)
        })
        .and_then(Acted::executed);
    assert!(
        matches!(result,Err(Error::Relational(e)) if matches!(*e,worth_relational::Error::MergePlanChanged))
    );
    assert_eq!(r.actor.pin().unwrap().row(anchor).unwrap().amount, 0);
}
