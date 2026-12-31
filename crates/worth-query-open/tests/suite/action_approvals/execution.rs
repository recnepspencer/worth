use super::*;

#[test]
fn a_revocation_before_or_during_execution_removes_the_approval() {
    for concurrent in [false, true] {
        let r = Review::new(&RamDisk::new());
        r.approve_pair();
        if !concurrent {
            r.revoke();
        }
        let mut calls = 0;
        let refused = r.author.act(Run::approved(&r.plan), |w, _| {
            calls += 1;
            if calls == 1 {
                r.revoke();
            }
            w.set(r.eco, Eco::RELEASED, 7)
        });
        assert_eq!(
            refused.unwrap_err().refusal_kind(),
            if concurrent {
                RefusalKind::Conflict
            } else {
                RefusalKind::Approval
            }
        );
        assert_eq!(calls, usize::from(concurrent));
        assert_eq!(
            r.release(None).unwrap_err().refusal_kind(),
            RefusalKind::Approval
        );
        assert_eq!(r.readiness().discarded[0].1, ApprovalDiscard::LacksAbility);
        assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 0);
        r.approve(2);
        r.release(None).unwrap();
    }
}

#[test]
fn concurrent_executors_spend_one_nonce_even_when_the_subject_is_unchanged() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let other = r.home.session(principal(&r.home, "other", EDITOR)).unwrap();
    let barrier = Barrier::new(2);
    let execute = |session: &Session<Qms>| {
        let mut first = true;
        session.act(Run::approved(&r.plan), |_, _| {
            if first {
                first = false;
                barrier.wait();
            }
            Ok(())
        })
    };
    let results = std::thread::scope(|scope| {
        let one = scope.spawn(|| execute(&other));
        [execute(&r.author), one.join().unwrap()]
    });
    assert_eq!(
        results
            .iter()
            .filter(|result| matches!(result, Ok(Acted::Executed(..))))
            .count(),
        1
    );
    assert!(matches!(
        results.into_iter().find_map(Result::err),
        Some(ref e) if matches!(worth_query_runtime::error_inner(e), worth_query_runtime::ErrorInner::HeadMoved { branch: MAIN })
    ));
    assert_eq!(
        r.release(None).unwrap_err().refusal_kind(),
        RefusalKind::Approval
    );
    assert_eq!(r.readiness().verdict, GateReadiness::Fail);
}

#[test]
fn rollback_preserves_approvals_and_recovery_preserves_the_spend() {
    let disk = RamDisk::new();
    let r = Review::new(&disk);
    r.approve_pair();
    let (id, plan, actor) = (r.eco.id(), r.plan, r.author.principal());
    let refused = r
        .author
        .act(Run::approved(&plan), |_, _| -> Result<(), Error> {
            Err(worth_query_host::Error::not_found_entity(id))
        });
    assert!(matches!(refused, Err(ref e) if e.kind() == worth_query_host::ErrorKind::NotFound));
    worth_query_ops::OpsHome::new(&r.home).checkpoint().unwrap();
    drop((r.home, r.qa, r.author));
    let home = open(&disk);
    let session = home.session(actor).unwrap();
    session.act(Run::approved(&plan), |_, _| Ok(())).unwrap();
    drop(session);
    drop(home);
    let home = open(&disk);
    let repeated = home
        .session(actor)
        .unwrap()
        .act(Run::approved(&plan), |_, _| Ok(()));
    assert_eq!(repeated.unwrap_err().refusal_kind(), RefusalKind::Approval);
}

#[test]
fn a_declared_bypass_requires_its_branch_ability_and_records_the_rule() {
    let r = Review::new(&RamDisk::new());
    let id = r.eco.id();
    let plan = r.author.plan_action(id, Override {}).unwrap();
    assert_ne!(plan.digest(), r.plan.digest());
    let run = || r.author.act(Run::approved(&plan), |_, _| Ok(()));
    assert_eq!(run().unwrap_err().refusal_kind(), RefusalKind::Approval);
    grant(
        &r.home,
        ("override", r.author.principal()),
        &[Role::Override.ability()],
        GrantTarget::Branch(MAIN),
    );
    run().unwrap();
    assert_eq!(
        r.author.commit_log(None, 1).unwrap().records()[0]
            .bypassed()
            .len(),
        1
    );
}

#[test]
fn changed_case_precedes_step_up_and_preserves_the_single_use_proof() {
    let r = Review::new(&RamDisk::new());
    let id = r.eco.id();
    let plan = r.author.plan_action(id, Certify {}).unwrap();
    for voter in &r.qa[..2] {
        voter.approve(&plan).unwrap();
    }
    let proof = issuer()
        .issue(
            &72,
            r.author.principal(),
            plan.proposal().intent(),
            [GrantTarget::Entity(id)],
        )
        .unwrap();
    let certify = |proof| {
        r.author.act(
            {
                let request = Run::approved(&plan);
                match proof {
                    Some(proof) => request.with_proof(proof),
                    None => request,
                }
            },
            |d, _| d.set(r.eco, Eco::RELEASED, 7),
        )
    };
    let revise = |revision| {
        r.author
            .act(Run::fresh(id, Edit {}), |d, _| {
                d.set(r.eco, Eco::REVISION, revision)
            })
            .and_then(Acted::executed)
            .unwrap();
    };
    assert!(
        matches!(certify(None), Err(ref e) if e.kind() == worth_query_host::ErrorKind::StepUpRequired)
    );
    revise(8);
    for offered in [Some(&proof), None] {
        assert_eq!(
            certify(offered).unwrap_err().refusal_kind(),
            RefusalKind::StalePlan
        );
    }
    assert_eq!(r.author.pin().unwrap().row(r.eco).unwrap().released, 0);
    revise(7);
    certify(Some(&proof)).and_then(Acted::executed).unwrap();
    assert_eq!(r.author.pin().unwrap().row(r.eco).unwrap().released, 7);
    assert!(matches!(
        certify(Some(&proof)),
        Err(ref e) if e.kind() == worth_query_host::ErrorKind::StepUpRequired));
}

#[test]
fn a_keyed_retry_challenges_then_replays_when_the_action_changed_its_own_case() {
    let r = Review::new(&RamDisk::new());
    let id = r.eco.id();
    let plan = r.author.plan_action(id, Certify {}).unwrap();
    for voter in &r.qa[..2] {
        voter.approve(&plan).unwrap();
    }
    let issue = |nonce| {
        issuer()
            .issue(
                &nonce,
                r.author.principal(),
                plan.proposal().intent(),
                [GrantTarget::Entity(id)],
            )
            .unwrap()
    };
    let original = issue(73);
    let fresh = issue(74);
    let mut calls = 0;
    let mut certify = |run, proof| {
        r.author.act(
            {
                let request = {
                    let request = Run::approved(&plan);
                    match run {
                        Some(key) => request.with_request_key(key),
                        None => request,
                    }
                };
                match proof {
                    Some(proof) => request.with_proof(proof),
                    None => request,
                }
            },
            |d, _| {
                calls += 1;
                d.set(r.eco, Eco::REVISION, 8)
            },
        )
    };
    let (_, committed) = certify(KEYED, Some(&original))
        .and_then(Acted::executed)
        .unwrap();
    assert_ne!(
        plan.digest(),
        r.author.plan_action(id, Certify {}).unwrap().digest()
    );
    let unused = Some(RunKey::unbounded([6; 32]).with_request([3; 32]));
    assert_eq!(
        certify(unused, None).unwrap_err().refusal_kind(),
        RefusalKind::StalePlan
    );
    let denied = certify(KEYED, Some(&original));
    assert!(
        matches!(denied, Err(ref __e) if __e.step_up_subject() == Some(id)),
        "{denied:?}"
    );
    assert!(matches!(
        certify(KEYED, Some(&fresh)),
        Ok(Acted::Replayed { stamp, .. }) if stamp == committed.stamp()
    ));
    assert_eq!(calls, 1);
}
