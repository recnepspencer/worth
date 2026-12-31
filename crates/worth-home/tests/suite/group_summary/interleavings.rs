//! Enumerate six independent choices. The oracle only sees authored
//! (pocket, cents) pairs, including zero, never index state or stamps.
use super::{
    admit, insert, principal, setup, total, Ability, Error, RamDisk, Value, BUCKET, MAIN, PRICE,
    SCOPE, SUM,
};
use worth_home::CommitOutcome;
use worth_relational::ConflictReason;

fn fold(rows: &[(i64, i64)], k: i64) -> (u64, i128) {
    rows.iter()
        .filter(|(p, _)| *p == k)
        .fold((0, 0), |(n, s), (_, v)| (n + 1, s + i128::from(*v)))
}

#[test]
fn two_tellers_prefix_and_publication_match_the_source_fold() {
    for seed in 0u64..64 {
        let (home, owner) = setup(&RamDisk::new());
        let who = principal(2);
        admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
        let b = home
            .act(MAIN, |tx| {
                insert(tx, owner, 7, 100)?;
                insert(tx, owner, 7, 0)
            })
            .unwrap()
            .0;
        let mut left = home.begin(MAIN, Some(who.into())).unwrap();
        let mut right = home.begin(MAIN, Some(who.into())).unwrap();
        let read = if seed & 1 == 0 { 7 } else { 8 };
        let pocket = if seed & 2 == 0 { 7 } else { 8 };
        let amount = if seed & 4 == 0 { 0 } else { 60 };
        let moved = seed & 8 != 0;
        let early = seed & 16 != 0;
        let restore = seed & 32 != 0;
        let initial = [(7, 100), (7, 0)];
        let edited = if moved { (8, 0) } else { (7, -60) };
        let prefix = [(7, 100), edited];
        if early {
            assert_eq!(
                left.group_total(SUM, owner, &[Value::Int(read)]).unwrap(),
                fold(&initial, read)
            );
        }
        if moved {
            left.put(b, BUCKET, vec![Value::Int(8)]).unwrap();
        } else {
            left.put(b, PRICE, vec![Value::Int(-60)]).unwrap();
        }
        let observed = left.group_total(SUM, owner, &[Value::Int(read)]).unwrap();
        assert_eq!(observed, fold(&prefix, read), "seed {seed}");
        if restore {
            left.put(
                b,
                if moved { BUCKET } else { PRICE },
                vec![Value::Int(if moved { 7 } else { 0 })],
            )
            .unwrap();
        }
        left.enqueue_effect(super::super::effect_ledger::intent(seed));
        insert(&mut right, owner, pocket, amount).unwrap();
        assert!(home.commit(right).is_committed());
        let receiving = [(7, 100), edited, (pocket, amount)];
        let valid = observed == fold(&receiving, read);
        let outcome = home.commit(left);
        if valid {
            assert!(outcome.is_committed(), "seed {seed}: {outcome:?}");
        } else {
            assert!(
                matches!(
                    outcome,
                    CommitOutcome::ProvenNoEffect(Error::Conflict(ConflictReason::ReadSetChanged))
                ),
                "seed {seed}: {outcome:?}"
            );
        }
        assert_eq!(
            home.effects().unwrap().len(),
            usize::from(valid),
            "seed {seed}"
        );
        let final_b = if valid && !restore { edited } else { (7, 0) };
        for k in [7, 8] {
            assert_eq!(
                total(&home, owner, k),
                fold(&[(7, 100), final_b, (pocket, amount)], k),
                "seed {seed}"
            );
        }
    }
}
