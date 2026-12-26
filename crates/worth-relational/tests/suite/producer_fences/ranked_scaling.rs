//! Ranked settlement scales quasi-linearly across distinct ranks without
//! rebuilding all buckets on every publication.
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

#[test]
fn two_thousand_distinct_ranks_avoid_quadratic_bucket_rebuilds() {
    let report = settle_distinct_ranks(2_000, ExecutionRequestPolicy::Serial);
    assert_eq!(report.evaluated, 4_000);
    // Incremental OrderedReady computes each rank once on entry (`O(N log N)`),
    // instead of rebuilding all buckets on every publication (`N*(N+1)/2 ≈ 2,001,000`).
    assert!(
        report.rank_lookups <= 4_500,
        "expected O(N log N) rank lookups, got {}",
        report.rank_lookups
    );
}
