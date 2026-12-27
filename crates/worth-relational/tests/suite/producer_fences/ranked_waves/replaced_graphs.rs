//! One window of ranks, whose first chain reads a settled output that the
//! commit has not loaded. Loading it replaces the settling graph, and every
//! node of it, under the chains still waiting in that window.
use super::*;

/// The rank of each run of the producer.
type Runs = Arc<Mutex<Vec<u64>>>;

/// Counts the earlier members' spans over its own score, after reading the
/// output of the member that `TAG` names.
fn schema(runs: Runs) -> Schema {
    let count = DerivedDecl::tracked(WINNER, move |reads, id| {
        runs.lock().unwrap().push(reads.rank()?.unwrap());
        if let Some(named) = reads.follow(id, TAG, 0)? {
            reads
                .get(named, WINNER)?
                .ok_or_else(|| Unproduced::refused("missing named output"))?;
        }
        let owner = reads.follow(id, OWNER, 0)?.unwrap();
        let [Value::Int(x)] = *reads.get(id, SCORE)?.unwrap() else {
            panic!("a score is an integer")
        };
        let hits = reads.probe_owned(owner, SPAN, IndexQuery::Stab(Value::Int(x)))?;
        reads.emit(
            ITEM,
            InlineBytes::default(),
            vec![
                (PARENT, vec![Value::Entity(owner)]),
                (POSITION, vec![Value::Int(x)]),
                (SPAN, vec![Value::Int(x), Value::Int(x + 1)]),
            ],
        )?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(hits.len() as u64)]))
    });
    indexed_items(ranked().table(ITEM))
        .aspect(AspectDecl::field(TAG, MEMBER, FieldPolicy::Open))
        .derived(
            count
                .emits(ITEM)
                .disclosed_emission(ITEM, PARENT)
                .ranked(RANK, OWNER, 1)
                .reads_indexes(),
        )
        .build()
        .unwrap()
}

#[test]
fn a_chain_retried_after_the_graph_is_replaced_settles_its_own_rank() {
    let runs = Runs::default();
    let mut twins = Twins::new(schema(runs.clone()));
    let (team, [named, _, first, second]) = twins.commit(|tx| {
        let team = tx
            .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
            .unwrap();
        let ids = [(1, 10), (2, 20), (3, 30), (4, 40)];
        (team, ids.map(|(rank, x)| insert(tx, team, rank, x)))
    });
    // The first loads the output it names. The second then writes the span
    // that the last one reads, so the last chain runs again.
    let last = twins.observed(
        |tx| {
            tx.put(first, TAG, vec![Value::Entity(named)]).unwrap();
            tx.put(second, SCORE, vec![Value::Int(50)]).unwrap();
            insert(tx, team, 5, 50)
        },
        |_| runs.lock().unwrap().clear(),
    );
    assert_eq!(twins.answer(first), Value::UInt(0));
    assert_eq!(twins.answer(second), Value::UInt(0));
    assert_eq!(twins.answer(last), Value::UInt(1));
    let report = twins.reports[1];
    assert_eq!(report.max_in_flight, 3, "one window holds all three");
    let mut runs = runs.lock().unwrap();
    runs.sort_unstable();
    assert_eq!(*runs, [3, 3, 4, 5, 5]);
    // Only the first attempt of the last chain is wasted: its retry stands.
    let speculated = (report.speculated_attempted, report.speculated_accepted);
    assert_eq!(speculated, (4, 3));
}
