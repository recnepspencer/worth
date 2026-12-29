use super::*;

#[test]
fn an_inherited_child_stage_preempts_the_next_rank() {
    let calls = Arc::new(Overlap::default());
    let child = DerivedDecl::tracked(CHILD, |reads, _| {
        Ok(DerivedOutput::Inline(vec![Value::UInt(
            reads.rank()?.unwrap(),
        )]))
    });
    let schema = items(Probe::Child, calls.clone())
        .aspect(AspectDecl::field(CHILD, ITEM, FieldPolicy::Open))
        .derived(child.ranked_auto(RANK, OWNER, &[], &[]))
        .build()
        .unwrap();
    let mut twins = Twins::new(schema);
    let reader = twins.commit(|tx| {
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        insert(tx, team, 1, 0);
        insert(tx, team, 2, 0)
    });
    assert_eq!(twins.answer(reader), Value::UInt(1));
    // The stale empty probe retries only once, after the child settled.
    assert_eq!(calls.0.lock().unwrap().calls, [2, 4, 0, 0]);
    assert!(twins.reports[1].dag_waves > 1);
}

#[test]
fn blocked_predecessor_reads_resume_on_the_accepted_prefix() {
    let sum = DerivedDecl::tracked(WINNER, |reads, _| {
        let mut total = 1;
        for id in reads.earlier()? {
            if let Some([Value::UInt(n)]) = reads.get(id, WINNER)?.as_deref() {
                total += n;
            }
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(total)]))
    });
    let mut twins = Twins::new(
        ranked()
            .derived(sum.ranked_auto(RANK, OWNER, &[], &[]).reads_indexes())
            .build()
            .unwrap(),
    );
    let ids = twins.commit(|tx| {
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        [4, 1, 3, 2].map(|rank| insert(tx, team, rank, 0))
    });
    assert_eq!(
        ids.map(|id| twins.answer(id)),
        [8, 1, 4, 2].map(Value::UInt)
    );
}

#[test]
fn the_earliest_refusal_wins_and_cycles_name_the_same_subject() {
    let seed = |tx: &mut Tx| {
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        for rank in [4, 3, 2, 1] {
            insert(tx, team, rank, 0);
        }
    };
    let refuse = DerivedDecl::tracked(WINNER, |reads, _| {
        Err(Unproduced::refused(format!(
            "rank {}",
            reads.rank()?.unwrap()
        )))
    });
    let twins = Twins::new(
        ranked()
            .derived(refuse.ranked_auto(RANK, OWNER, &[], &[]).reads_indexes())
            .build()
            .unwrap(),
    );
    assert_eq!(twins.refusal(seed), Error::Producer("rank 1".into()));

    let cycle = DerivedDecl::tracked(TAG, |reads, id| {
        reads.get(id, TAG)?;
        Ok(DerivedOutput::Absent)
    });
    let twins = Twins::new(
        items(Probe::Spatial, Arc::default())
            .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
            .derived(cycle)
            .build()
            .unwrap(),
    );
    assert!(matches!(
        twins.refusal(seed),
        Error::DerivedCycle { output: TAG, .. }
    ));
}

#[test]
fn discarded_attempts_do_not_spend_the_serial_work_budget() {
    for ceiling in 1..6 {
        let twins = Twins::new(items(Probe::Spatial, Arc::default()).build().unwrap());
        let failure = twins.refusal(|tx| {
            let ceiling = std::num::NonZeroU64::new(ceiling).unwrap();
            tx.set_budget(worth_exec::ExecutionBudget::bounded(
                ceiling,
                std::num::NonZeroU64::MAX,
            ));
            let team = tx
                .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
                .unwrap();
            insert(tx, team, 1, 0);
            insert(tx, team, 2, 0);
        });
        assert!(matches!(
            failure,
            Error::Exec(worth_exec::Error::WorkCeilingReached { .. })
        ));
    }
}

#[test]
fn a_late_probe_checks_every_write_in_the_prefix() {
    let calls = Arc::new(Overlap::default());
    let mut twins = Twins::new(items(Probe::Spatial, calls.clone()).build().unwrap());
    let ids = twins.commit(|tx| {
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        [(1, 0), (2, 10), (3, 20), (4, 0)].map(|(rank, x)| insert(tx, team, rank, x))
    });
    assert_eq!(
        ids.map(|id| twins.answer(id)),
        [0, 0, 0, 1].map(Value::UInt)
    );
    assert_eq!(calls.0.lock().unwrap().calls, [2, 2, 2, 4]);
    twins.commit(|tx| {
        for (id, x) in ids.into_iter().zip([30, 11, 21, 1]) {
            tx.put(id, SCORE, vec![Value::Int(x)]).unwrap();
        }
    });
    // The old image at zero leaves rank four's closed interval.
    assert_eq!(twins.answer(ids[3]), Value::UInt(0));
    assert_eq!(calls.0.lock().unwrap().calls, [4, 4, 4, 8]);
}
