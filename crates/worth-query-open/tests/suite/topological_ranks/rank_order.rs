use super::*;
use worth_query_ops::OpsRefTransactionExt;
use worth_query_ops::OpsSessionExt;

#[test]
fn fresh_disjoint_rank_preserves_existing_rows_and_reopens_without_settlement() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, calls.clone());
    let (s, tasks @ [base, ..]) = seed(&home);
    let plan = s.pin().unwrap().row(base).unwrap().plan;
    let stamps = tasks.map(|id| s.pin().unwrap().stamp(id).unwrap().unwrap());
    let e = edit(&s, |w| {
        let e = w.insert(Task {
            plan,
            position: u64::MAX,
            effort: 1,
        })?;
        w.relate::<Member>(e, plan)?;
        w.relate::<Precedes>(base, e)?;
        Ok(e)
    })
    .unwrap();
    assert_eq!(
        tasks.map(|id| s.pin().unwrap().stamp(id).unwrap().unwrap()),
        stamps
    );
    assert_eq!(ranks(&s.pin().unwrap(), tasks), [0, 10, 20, 30, 40]);
    let who = s.principal();
    drop(s);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    assert!(calls.swap(0, Ordering::Relaxed) > 0);
    let reopened = open(&disk, calls.clone());
    let session = reopened.session(who).unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(ranks(&pin, tasks), [0, 10, 20, 30, 40]);
    assert_eq!(pin.output::<Slot>(e).unwrap(), Some(u64::MAX));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn equal_ranks_follow_entity_order_after_eligible_predecessors() {
    let home = open(&RamDisk::new(), Arc::default());
    let (s, mut tasks) = seed(&home);
    edit(&s, |w| {
        for id in tasks.into_iter().rev() {
            w.set(id, Task::POSITION, 7)?;
        }
        Ok(())
    })
    .unwrap();
    // Only the base is ready initially. All other rows then tie.
    tasks[1..].sort_by_key(|id| id.id());
    assert_eq!(vector("tied"), ranks(&s.pin().unwrap(), tasks));
}

#[test]
fn assembly_refuses_duplicate_ranks_unregistered_relations_and_wrong_endpoints() {
    use worth_query_decl::{ProgramDecl, WorthProgram};
    const RULE: TopologicalRank =
        TopologicalRank::new(Task::POSITION, &Member::RELATION, &[Before::RELATION]);
    const WRONG: TopologicalRank =
        TopologicalRank::new(Task::POSITION, &Member::RELATION, &[Member::RELATION]);
    const WRONG_OWNER: TopologicalRank =
        TopologicalRank::new(Task::POSITION, &Before::RELATION, &[Precedes::RELATION]);
    let parts = Schedule::PARTS;
    for invalid in [
        worth_query_decl::lowering::ProgramParts {
            topological_ranks: &[RULE, RULE],
            ..parts
        },
        worth_query_decl::lowering::ProgramParts {
            topological_ranks: &[WRONG],
            ..parts
        },
        worth_query_decl::lowering::ProgramParts {
            topological_ranks: &[WRONG_OWNER],
            ..parts
        },
        worth_query_decl::lowering::ProgramParts {
            relations: &[Member::RELATION, Before::RELATION],
            ..parts
        },
        worth_query_decl::lowering::ProgramParts {
            producers: &[],
            ..parts
        },
    ] {
        assert!(matches!(
            ProgramDecl::assemble(Schedule::NAME, 1, &invalid),
            Err(worth_query_decl::Error::InvalidDeclaration { .. })
        ));
    }
}

#[test]
fn signed_trial_and_publication_keep_the_reviewed_order() {
    use worth_query_decl::Ability;
    use worth_query_host::GrantTarget;
    use worth_query_ops::{SignedMergePreparation, SignedMergeStatus};
    let home = open(&RamDisk::new(), Arc::default());
    let (s, tasks @ [base, a, _, c, d]) = seed(&home);
    let owner = s.pin().unwrap().row(base).unwrap().plan;
    let side = s.branches().create("side").unwrap();
    s.branches().switch(side).unwrap();
    edit(&s, |w| w.relate::<Before>(c, d)).unwrap();
    s.branches().switch(MAIN).unwrap();
    edit(&s, |w| {
        w.set(d, Task::POSITION, 5)?;
        w.relate::<Precedes>(d, a)
    })
    .unwrap();
    let reviewer = principal(&home, "reviewer", &[OWNER, &[Ability::Approve]].concat());
    super::super::fixture::grant(
        &home,
        ("review side", reviewer),
        OWNER,
        GrantTarget::Branch(side),
    );
    let refs = s.branches().ref_transaction().unwrap();
    let review = refs.review(side).unwrap();
    let preview = review.with_candidate(|pin| Ok(ranks(pin, tasks))).unwrap();
    assert_eq!(vector("crossed"), preview);
    let plan = refs
        .plan_signed_merge(&review, [1; 32], owner.id(), Sign {}, |w, _| {
            w.set(owner, Plan::NUMBER, 2)
        })
        .unwrap();
    home.session(reviewer)
        .unwrap()
        .branches()
        .approve(plan.proposal())
        .unwrap();
    let (_, trial) = s
        .inspect_signed_merge(&plan, |_, pin| Ok(ranks(pin, tasks)))
        .unwrap();
    assert_eq!(trial, preview);
    let SignedMergePreparation::Staged(stage, prepared) = s
        .prepare_signed_merge(&plan, None, |pin| Ok(ranks(pin, tasks)))
        .unwrap()
    else {
        panic!("expected an approved merge")
    };
    assert_eq!(prepared, preview);
    assert!(matches!(
        s.publish_signed_merge(stage).unwrap(),
        SignedMergeStatus::Published(_)
    ));
    let pin = s.pin().unwrap();
    assert_eq!(ranks(&pin, tasks), preview);
    assert_eq!(pin.row(owner).unwrap().number, 2);
}
