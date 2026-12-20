use super::*;
fn overlap_proof(separate: bool) {
    let overlap = Arc::new(Overlap::default());
    let mut twins = Twins::new(items(Probe::Spatial, overlap.clone()).build().unwrap());
    let before = |at| {
        let mut counts = overlap.0.lock().unwrap();
        if at == 1 {
            assert_eq!(counts.calls, [1; 4]);
            assert_eq!(counts.peak, 1);
        }
        *counts = Counts {
            wait_for: if at == 1 { 4 } else { 0 },
            ..Default::default()
        };
    };
    let check = |twins: &Twins, ids: &[EntityId]| {
        let counts = overlap.0.lock().unwrap();
        assert_eq!(counts.calls, [1; 4]);
        assert_eq!(counts.peak, 4, "separate={separate} step={}", twins.step);
        for &id in ids {
            assert_eq!(twins.answer(id), Value::UInt(0));
        }
    };
    let ids = twins.observed(
        |tx| {
            let mut owner = tx
                .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
                .unwrap();
            [1, 2, 3, 4].map(|rank| {
                if separate && rank > 1 {
                    owner = tx
                        .create_owner(TEAM, ScopeKey::__from_raw_storage(rank))
                        .unwrap();
                }
                insert(tx, owner, rank, if separate { 0 } else { rank as i64 * 10 })
            })
        },
        before,
    );
    check(&twins, &ids);
    twins.observed(
        |tx| {
            for (i, id) in ids.iter().copied().enumerate() {
                tx.put(
                    id,
                    SCORE,
                    vec![Value::Int(if separate { 2 } else { i as i64 * 10 + 12 })],
                )
                .unwrap();
            }
        },
        before,
    );
    check(&twins, &ids);
}

#[test]
fn disjoint_boxes_on_one_owner_run_once_in_parallel() {
    overlap_proof(false);
}

#[test]
fn identical_boxes_on_different_owners_run_once_in_parallel() {
    overlap_proof(true);
}

#[test]
fn a_moved_writer_delays_its_woken_reader_but_not_a_later_disjoint_rank() {
    let overlap = Arc::new(Overlap::default());
    let mut twins = Twins::new(items(Probe::Spatial, overlap.clone()).build().unwrap());
    let [writer, reader, distant] = twins.commit(|tx| {
        let owner = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        [(4, 0), (2, 0), (3, 20)].map(|(rank, x)| insert(tx, owner, rank, x))
    });
    assert_eq!(twins.answer(reader), Value::UInt(0));
    twins.observed(
        |tx| {
            // Moving the existing box into the prefix wakes rank two.
            // The writer then removes it from the reader's extent.
            tx.put(writer, RANK, vec![Value::UInt(1)]).unwrap();
            tx.put(writer, SCORE, vec![Value::Int(10)]).unwrap();
            tx.put(distant, SCORE, vec![Value::Int(21)]).unwrap();
        },
        |at| {
            let mut counts = overlap.0.lock().unwrap();
            if at == 1 {
                assert_eq!(counts.calls, [1, 1, 1, 0]);
                assert_eq!(counts.peak, 1);
            }
            *counts = Counts {
                wait_for: if at == 1 { 2 } else { 0 },
                ..Default::default()
            };
        },
    );
    let mut counts = overlap.0.lock().unwrap();
    assert_eq!(counts.calls, [1, 1, 1, 0]);
    counts.first.sort_unstable();
    assert_eq!(counts.first, [1, 3]);
    assert_eq!(counts.peak, 2);
    assert_eq!(twins.answer(reader), Value::UInt(0));
}
