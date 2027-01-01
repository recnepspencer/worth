use super::*;

#[test]
fn a_merge_carries_consumed_births_before_a_new_root() {
    let w = start_with(terminal(&RamDisk::new()), 0);
    let source = w.fork();
    w.mode(1).unwrap();
    let consumed = current(&w.s)[0].name;
    w.mode(2).unwrap();
    w.mode(0).unwrap();
    w.mode(1).unwrap();
    let expected = current(&w.s);
    let b = w.s.branches();
    b.switch(MAIN).unwrap();
    w.price(72);
    let review = b
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let shown = review.with_candidate(|view| histories(view)).unwrap();
    assert_eq!(shown, expected);
    b.ref_transaction().unwrap().land(review, None).unwrap();
    assert_eq!(current(&w.s), expected);
    assert!(matches!(
        w.s.pin()
            .unwrap()
            .resolve_name(consumed, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Retired { .. }
    ));
}

#[test]
fn publishing_a_preview_keeps_the_departing_image_and_runs_nothing() {
    let calls = Arc::new(AtomicUsize::new(0));
    let w = start_with(counted(&RamDisk::new(), calls.clone()), 1);
    let root = current(&w.s)[0].name;
    let (shown, prepared) =
        w.s.with((
            &w.s.plan(Ship::one(ShipOp::SetOrderMode {
                order: w.order,
                mode: 2,
            }))
            .unwrap(),
            None,
        ))
        .and_then(|proposal| proposal.inspect(|_, head| histories(head)))
        .and_then(worth_query_host::Proposal::settled)
        .unwrap();
    assert_eq!(shown.len(), 2);
    assert!(shown.iter().all(|p| p.parents == [root]));
    let before = calls.load(Ordering::Relaxed);
    prepared.publish().unwrap();
    assert_eq!(current(&w.s), shown);
    assert_eq!(calls.load(Ordering::Relaxed), before);
}

#[test]
fn a_renewable_root_preserves_only_the_unconsumed_holder() {
    use crate::suite::lean_vectors::{definition, numbers};
    let w = start_with(terminal(&RamDisk::new()), 1);
    let original = current(&w.s)[0].entity;
    let mut ids = vec![original];
    w.price(72);
    ids.push(current(&w.s)[0].entity);
    for steps in [&[0, 1][..], &[2, 0, 1][..]] {
        for &step in steps {
            w.mode(step).unwrap();
        }
        ids.push(current(&w.s)[0].entity);
    }
    let model = include_str!(
        "../../../../../../../proofs/lean/composition/reference_cohort/CohortNames.lean"
    );
    let trace = ids
        .into_iter()
        .map(|id| u64::from(id != original))
        .collect::<Vec<_>>();
    assert_eq!(trace, numbers(definition(model, "lineageVector")));
}
