use super::*;
use worth_query_ops::OpsSessionExt;

#[test]
fn a_revocation_before_or_during_execution_removes_the_approval() {
    for concurrent in [false, true] {
        let r = Review::new(&RamDisk::new());
        r.approve_pair();
        if !concurrent {
            r.revoke();
        } else {
            let _ = r.hooks.home.set(r.home.clone());
            *r.hooks.mid.lock().unwrap() = MidAttempt::RevokeTwoQa;
        }
        let refused = r.author.execute(&r.plan, None);
        *r.hooks.mid.lock().unwrap() = MidAttempt::None;
        assert_eq!(
            refused.unwrap_err().kind(),
            if concurrent {
                RefusalKind::Conflict
            } else {
                RefusalKind::Approval
            }
        );
        assert_eq!(
            r.hooks.calls.load(Ordering::SeqCst),
            usize::from(concurrent)
        );
        assert_eq!(r.release(None).unwrap_err().kind(), RefusalKind::Approval);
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
    let barrier = Arc::new(Barrier::new(2));
    *r.hooks.mid.lock().unwrap() = MidAttempt::WaitBarrier(barrier);
    let results = std::thread::scope(|scope| {
        let one = scope.spawn(|| other.execute(&r.plan, None));
        [r.author.execute(&r.plan, None), one.join().unwrap()]
    });
    *r.hooks.mid.lock().unwrap() = MidAttempt::None;
    assert_eq!(
        results
            .iter()
            .filter(|result| matches!(result, Ok(_)))
            .count(),
        1
    );
    assert!(matches!(
        results.into_iter().find_map(Result::err),
        Some(ref e) if matches!(worth_query_runtime::error_inner(&worth_query_host::Error::from(e.clone())), worth_query_runtime::ErrorInner::HeadMoved { branch: MAIN })
    ));
    assert_eq!(r.release(None).unwrap_err().kind(), RefusalKind::Approval);
    assert_eq!(r.readiness().verdict, GateReadiness::Fail);
}

#[test]
fn rollback_preserves_approvals_and_recovery_preserves_the_spend() {
    let disk = RamDisk::new();
    let r = Review::new(&disk);
    r.approve_pair();
    let (id, plan, actor) = (r.eco.id(), r.plan, r.author.principal());
    *r.hooks.mid.lock().unwrap() = MidAttempt::FailNotFound(id);
    let refused = r.author.execute(&plan, None);
    *r.hooks.mid.lock().unwrap() = MidAttempt::None;
    assert!(matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound));
    worth_query_ops::OpsHome::new(&r.home).checkpoint().unwrap();
    drop((r.home, r.qa, r.author));
    let (home, _) = open(&disk);
    let session = home.session(actor).unwrap();
    session.execute(&plan, None).unwrap();
    drop(session);
    drop(home);
    let (home, _) = open(&disk);
    let repeated = home.session(actor).unwrap().execute(&plan, None);
    assert_eq!(repeated.unwrap_err().kind(), RefusalKind::Approval);
}

#[test]
fn a_declared_bypass_requires_its_branch_ability_and_records_the_rule() {
    let r = Review::new(&RamDisk::new());
    let plan = r.author.plan(Override { eco: r.eco }).unwrap();
    assert_ne!(plan.digest(), r.plan.digest());
    let run = || r.author.execute(&plan, None);
    assert_eq!(run().unwrap_err().kind(), RefusalKind::Approval);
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
    let plan = r.author.plan(Certify { eco: r.eco }).unwrap();
    for voter in &r.qa[..2] {
        voter.branches().approve(plan.proposal().unwrap()).unwrap();
    }
    let proof = issuer()
        .issue(
            &72,
            r.author.principal(),
            plan.proposal().unwrap().intent(),
            [GrantTarget::Entity(id)],
        )
        .unwrap();
    let certify = |proof| r.author.execute(&plan, proof);
    let revise = |revision| {
        r.author
            .act(SetEcoRevision {
                row: r.eco,
                value: revision,
            })
            .unwrap();
    };
    assert!(
        matches!(certify(None), Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired)
    );
    revise(8);
    for offered in [Some(&proof), None] {
        assert_eq!(certify(offered).unwrap_err().kind(), RefusalKind::StalePlan);
    }
    assert_eq!(r.author.pin().unwrap().row(r.eco).unwrap().released, 0);
    revise(7);
    certify(Some(&proof)).unwrap();
    assert_eq!(r.author.pin().unwrap().row(r.eco).unwrap().released, 7);
    assert!(matches!(
        certify(Some(&proof)),
        Err(ref e) if e.category() == worth_query_host::ErrorKind::StepUpRequired));
}

#[test]
fn a_keyed_retry_challenges_then_replays_when_the_action_changed_its_own_case() {
    let r = Review::new(&RamDisk::new());
    let id = r.eco.id();
    r.hooks.certify_set_revision.store(true, Ordering::SeqCst);
    let plan = r.author.plan(Certify { eco: r.eco }).unwrap();
    for voter in &r.qa[..2] {
        voter.branches().approve(plan.proposal().unwrap()).unwrap();
    }
    let issue = |nonce| {
        issuer()
            .issue(
                &nonce,
                r.author.principal(),
                plan.proposal().unwrap().intent(),
                [GrantTarget::Entity(id)],
            )
            .unwrap()
    };
    let original = issue(73);
    let fresh = issue(74);
    let certify = |run, proof| {
        r.author.execute(
            &match run {
                Some(key) => plan.clone().keyed(key),
                None => plan.clone(),
            },
            proof,
        )
    };
    let made = certify(KEYED, Some(&original)).unwrap();
    assert_ne!(
        plan.digest(),
        r.author.plan(Certify { eco: r.eco }).unwrap().digest()
    );
    let unused = Some(IdempotencyKey::unbounded([6; 32]));
    assert_eq!(
        certify(unused, None).unwrap_err().kind(),
        RefusalKind::StalePlan
    );
    let denied = certify(KEYED, Some(&original));
    assert!(
        matches!(denied, Err(ref __e) if __e.step_up_subject() == Some(id)),
        "{denied:?}"
    );
    assert_eq!(certify(KEYED, Some(&fresh)).unwrap(), made);
    assert_eq!(r.hooks.certify_calls.load(Ordering::SeqCst), 1);
}
