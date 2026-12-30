//! Ranked settlement scales quasi-linearly across distinct ranks, neither
//! rebuilding every bucket nor revisiting what remains on each publication.
use super::*;
use std::sync::Mutex;
use worth_relational::DerivedReport;
use worth_value::Footprint;

const MEASURE: SchemaAspectId = SchemaAspectId::new(26);
/// Visits are counted, not timed, so these sizes tell `N log N` from `N * N`
/// by a factor of seven. A debug build also walks the whole graph after each
/// of its `N` publications, which makes larger ones slow and proves no more.
const RANKS: [u64; 2] = [250, 500];

fn disjoint_ranked_schema() -> Schema {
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
        .derived(posting.footprint(RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .derived(compute.ranked(RANK, OWNER).reads_indexes())
        .build()
        .unwrap()
}

/// The score and stage of each producer run, in order.
type Runs = Arc<Mutex<Vec<(i64, u16)>>>;

/// What makes each rank wait for the one before it, across both stages.
#[derive(Clone, Copy, PartialEq)]
enum Chain {
    /// Every member shares one authored key.
    Shared,
    /// No two share a key, but the first stage of each reads the last output
    /// of the member before it, which only running it can tell.
    Discovered,
}

/// The second stage binds the first's output.
fn chained_schema(chain: Chain, runs: &Runs) -> Schema {
    let key = move |cells: &[Value]| {
        let own = match cells {
            [Value::UInt(rank)] => *rank,
            [Value::Int(score)] => score.unsigned_abs(),
            _ => panic!("a rank or a score"),
        };
        Footprint::Keys(vec![if chain == Chain::Shared { 1 } else { own }])
    };
    let (measures, computes) = (runs.clone(), runs.clone());
    let note = |runs: &Runs, score: &[Value], stage| {
        let [Value::Int(score)] = *score else {
            panic!("a score is an integer")
        };
        runs.lock().unwrap().push((score, stage));
    };
    let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let measure = DerivedDecl::tracked(MEASURE, move |reads, id| {
        let score = reads.get(id, SCORE)?.unwrap();
        let prior = reads.get(id, TAG)?.filter(|_| chain == Chain::Discovered);
        if let Some([Value::Entity(prior)]) = prior.as_deref() {
            reads.get(*prior, WINNER)?;
        }
        note(&measures, &score, 0);
        Ok(DerivedOutput::Inline(score.to_vec()))
    });
    let compute = DerivedDecl::tracked(WINNER, move |reads, id| {
        let owner = reads.follow(id, OWNER, 0)?.unwrap();
        let _ = reads.probe_earlier(owner, SCORE, neighbor(false))?;
        let measured = reads.get(id, MEASURE)?.unwrap();
        note(&computes, &measured, 1);
        Ok(DerivedOutput::Inline(measured.to_vec()))
    });
    members()
        .aspect(field)
        .derived(posting.footprint(RANK, move |rank| Ok(key(rank).into())))
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(MEASURE, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .derived(
            measure
                .ranked(RANK, OWNER)
                .observes(Observed::Aspect(WINNER), Reach::EarlierRanks),
        )
        .derived(
            compute
                .ranked(RANK, OWNER)
                .footprint(MEASURE, move |score| Ok(key(score).into()))
                .reads_indexes(),
        )
        .build()
        .unwrap()
}

fn settle_distinct_ranks(
    schema: Schema,
    count: u64,
    policy: ExecutionRequestPolicy,
) -> DerivedReport {
    let db = Race::new(schema);
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let mut prior = None;
    for rank in 1..=count {
        let id = tx.create_child(MEMBER, team).unwrap();
        tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
        tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
        tx.put(id, SCORE, vec![Value::Int(rank as i64)]).unwrap();
        if let Some(prior) = prior.replace(id) {
            tx.put(id, TAG, vec![Value::Entity(prior)]).unwrap();
        }
    }
    let mut prepared = Prepared::seal_tx(tx, None, None, policy, db.store.blobs(), &|| {
        Ok(worth_value::Timestamp::UNIX_EPOCH)
    })
    .unwrap();
    let (report, _) = prepared.take_details();
    report
}

#[test]
fn disjoint_ranked_roots_scale_across_distinct_ranks() {
    let serial = settle_distinct_ranks(
        disjoint_ranked_schema(),
        200,
        ExecutionRequestPolicy::Serial,
    );
    assert_eq!(serial.evaluated, 400);
    let parallel = settle_distinct_ranks(
        disjoint_ranked_schema(),
        200,
        ExecutionRequestPolicy::Automatic(4.try_into().unwrap()),
    );
    assert_eq!(parallel.evaluated, 400);
}

/// Visits to nodes and producer queues stay within a constant of `N log N`
/// for both serial and parallel execution.
#[test]
fn scheduler_visits_stay_quasi_linear_in_distinct_ranks() {
    let parallel = ExecutionRequestPolicy::Automatic(4.try_into().unwrap());
    for policy in [ExecutionRequestPolicy::Serial, parallel] {
        for count in RANKS {
            let report = settle_distinct_ranks(disjoint_ranked_schema(), count, policy);
            assert_eq!(report.evaluated, 2 * count);
            // Each rank enters once: its order is computed once.
            assert!(
                report.rank_lookups <= 2 * count + 500,
                "{policy:?} {count}: {} rank lookups",
                report.rank_lookups
            );
            // Visiting what remains at each of `N` steps would take
            // `N * (N + 1) / 2`: 125,250 at 500 ranks, over a bound of 16,000.
            let bound = 4 * count * u64::from(count.ilog2());
            assert!(
                (count..=bound).contains(&report.scheduler_visits),
                "{policy:?} {count}: {} visits over {bound}",
                report.scheduler_visits
            );
        }
    }
}

/// A chain of ranks settles one rank at a time, in two dispatches each.
/// None of them looks at the ranks still waiting.
fn settle_chain(chain: Chain) {
    for count in RANKS {
        let runs = Runs::default();
        let serial = ExecutionRequestPolicy::Serial;
        let report = settle_distinct_ranks(chained_schema(chain, &runs), count, serial);
        // A rank finishes every stage before the next one starts.
        let ranks = 1..=i64::try_from(count).unwrap();
        let order: Vec<_> = ranks.flat_map(|rank| [(rank, 0), (rank, 1)]).collect();
        assert_eq!(*runs.lock().unwrap(), order);
        assert_eq!(report.dag_waves, order.len(), "one rank in each wave");
        // Looking at what remains at each of `2 * N` dispatches would take
        // over `N * N`: 250,000 at 500 ranks, over a bound of 32,000.
        let bound = 8 * count * u64::from(count.ilog2());
        assert!(
            (count..=bound).contains(&report.scheduler_visits),
            "{count}: {} visits over {bound}",
            report.scheduler_visits
        );
    }
}

#[test]
fn scheduler_visits_stay_quasi_linear_in_a_shared_footprint_chain() {
    settle_chain(Chain::Shared);
}

#[test]
fn scheduler_visits_stay_quasi_linear_in_a_discovered_chain() {
    settle_chain(Chain::Discovered);
}

#[test]
fn ranked_emitter_boundaries_visit_only_the_closing_cut() {
    let run = |count, recursive| {
        let emitted = TableId::new(51);
        let owner = SchemaAspectId::new(52);
        let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
        let writer = DerivedDecl::tracked(WINNER, move |r, id| {
            let key = worth_value::InlineBytes::default();
            let team = r.follow(id, OWNER, 0)?.unwrap();
            r.emit(
                emitted,
                key.clone(),
                vec![(owner, vec![Value::Entity(team)])],
            )?;
            let score = r.get(id, SCORE)?.unwrap();
            let [Value::Int(value)] = *score else {
                panic!()
            };
            r.emit_birth(
                emitted,
                key,
                51,
                worth_value::InlineBytes::try_new(value.to_le_bytes()).unwrap(),
            )?;
            Ok(DerivedOutput::Inline(score.to_vec()))
        })
        .ranked(RANK, OWNER)
        .emits(emitted)
        .disclosed_emission(emitted, owner);
        let writer = if recursive {
            writer.observes(Observed::Names(emitted), Reach::EarlierRanks)
        } else {
            writer
        };
        let schema = members_with_outputs(&[(emitted, owner)])
            .naming(worth_relational::NamingScheme::new(51))
            .aspect(field)
            .derived(posting.footprint(RANK, |_| Ok(Footprint::Keys(vec![1]).into())))
            .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
            .derived(writer)
            .build()
            .unwrap();
        let report = settle_distinct_ranks(schema, count, ExecutionRequestPolicy::Serial);
        assert!(report.settlement_waves >= count as usize, "{report:?}");
        assert!(
            report.scheduler_visits < 6 * count * u64::from(count.ilog2()),
            "{report:?}"
        );
        report.scheduler_visits
    };
    for recursive in [false, true] {
        let small = run(48, recursive);
        let large = run(192, recursive);
        assert!(large < 7 * small, "{small} -> {large}");
    }
}
