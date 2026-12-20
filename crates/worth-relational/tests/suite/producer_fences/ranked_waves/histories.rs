use super::*;

#[test]
fn seeded_edits_reorders_insertions_and_deletions_preserve_every_commit() {
    for seed in 0..8_u64 {
        let mut twins = Twins::new(items(Probe::History, Arc::default()).build().unwrap());
        let (team, mut rows) = twins.commit(|tx| {
            let team = tx
                .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
                .unwrap();
            (
                team,
                [1, 2, 3, 4].map(|rank| insert(tx, team, rank, rank as i64 * 4)),
            )
        });
        for step in 0..16_u64 {
            let bytes = worth_id::derive(
                worth_id::Domain::Slot,
                &[&seed.to_le_bytes(), &step.to_le_bytes()],
            );
            let a = usize::from(bytes[0] % 4);
            let b = (a + 1 + usize::from(bytes[1] % 3)) % 4;
            let x = i64::from(bytes[2] % 4) * 4;
            let y = i64::from(bytes[3] % 4) * 4;
            let edit = |tx: &mut Tx| {
                let mut next = rows;
                match bytes[4] % 4 {
                    0 => {
                        tx.delete(rows[a]).unwrap();
                        next[a] = insert(tx, team, a as u64 + 1, x);
                    }
                    1 => {
                        next.swap(a, b);
                        for i in [a, b] {
                            tx.put(next[i], RANK, vec![Value::UInt(i as u64 + 1)])
                                .unwrap();
                        }
                    }
                    _ => tx.put(rows[a], SCORE, vec![Value::Int(x)]).unwrap(),
                }
                tx.put(next[b], SCORE, vec![Value::Int(y)]).unwrap();
                next
            };
            if step % 5 == 0 {
                let error = twins.refusal(|tx| {
                    let next = edit(tx);
                    tx.put(next[a], RANK, vec![Value::UInt(b as u64 + 1)])
                        .unwrap();
                });
                assert!(matches!(
                    error,
                    Error::RuleViolated {
                        rule: "distinct_subject_ranks",
                        ..
                    }
                ));
            }
            rows = twins.commit(edit);
            for root in &twins.roots {
                let mut tx = twins.db.begin(root, 200);
                for &id in &rows {
                    let strong = tx.targets(STRONG, id).unwrap();
                    assert_eq!(strong.len(), 1);
                    assert_eq!(strong, tx.targets(WEAK, id).unwrap());
                }
            }
        }
    }
}
