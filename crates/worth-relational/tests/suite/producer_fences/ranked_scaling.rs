//! Ranked settlement scales quasi-linearly across distinct ranks, neither
//! rebuilding every bucket nor revisiting what remains on each publication.
use super::*;
use worth_relational::DerivedReport;

fn undeclared_ranked_schema() -> Schema {
    let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let compute = DerivedDecl::tracked(WINNER, |reads, id| {
        let [Value::Int(x)] = *reads.get(id, SCORE)?.unwrap() else {
            return Ok(DerivedOutput::Inline(vec![Value::Int(0)]));
        };
        let owner = reads.follow(id, OWNER, 0)?.unwrap();
        let _ = reads.probe_earlier(owner, SCORE, neighbor(false))?;
        Ok(DerivedOutput::Inline(vec![Value::Int(x + 1)]))
    });
    members()
        .aspect(field)
        .derived(posting)
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .derived(compute.ranked(RANK, OWNER, 1).reads_indexes())
        .build()
        .unwrap()
}

fn settle_distinct_ranks(count: u64, policy: ExecutionRequestPolicy) -> DerivedReport {
    let db = Race::new(undeclared_ranked_schema());
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    for rank in 1..=count {
        let id = tx.create_child(MEMBER, team).unwrap();
        tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
        tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
        tx.put(id, SCORE, vec![Value::Int(rank as i64)]).unwrap();
    }
    let mut prepared = Prepared::seal_tx(tx, None, None, policy, db.store.blobs(), &|| {
        Ok(worth_value::Timestamp::UNIX_EPOCH)
    })
    .unwrap();
    let (report, _, _) = prepared.take_details();
    report
}

#[test]
fn undeclared_ranked_roots_scale_across_distinct_ranks() {
    let serial = settle_distinct_ranks(200, ExecutionRequestPolicy::Serial);
    assert_eq!(serial.evaluated, 400);
    let parallel = settle_distinct_ranks(
        200,
        ExecutionRequestPolicy::Automatic(4.try_into().unwrap()),
    );
    assert_eq!(parallel.evaluated, 400);
}

/// Every node and producer queue the scheduler looks at, in canonical and
/// speculative decisions alike, stays within a constant of `N log N`.
#[test]
fn scheduler_visits_stay_quasi_linear_in_distinct_ranks() {
    let parallel = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    for policy in [ExecutionRequestPolicy::Serial, parallel] {
        for count in [250_u64, 2_000] {
            let report = settle_distinct_ranks(count, policy);
            assert_eq!(report.evaluated, 2 * count);
            // Each rank enters once: its order is computed once.
            assert!(
                report.rank_lookups <= 2 * count + 500,
                "{policy:?} {count}: {} rank lookups",
                report.rank_lookups
            );
            // Visiting what remains at each of `N` steps would take
            // `N * (N + 1) / 2`: 2,001,000 at 2,000 ranks.
            let bound = 4 * count * u64::from(count.ilog2());
            assert!(
                (count..=bound).contains(&report.scheduler_visits),
                "{policy:?} {count}: {} visits over {bound}",
                report.scheduler_visits
            );
        }
    }
}
