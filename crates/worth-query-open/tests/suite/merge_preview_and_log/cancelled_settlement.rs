//! Whoever asked for a preview can cancel it while it settles: the preview
//! answers with the cancel and hands its worker back. The host issues that
//! work itself, so the cancellable request is made of the engine beneath it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use worth_authz::{FieldPolicy, RebacPolicy};
use worth_exec::{
    issue_root_work, unbounded_budget, CancellationSource, ExecutionRequestPolicy, ExecutionStop,
};
use worth_home::{ForkNote, Home, HomeConfig, MergePreview};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_query_decl::lowering::Value;
use worth_query_decl::ScopeKey;
use worth_query_host::MAIN;
use worth_query_open::{RamDisk, RamMedia};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, Error, Resolutions, Schema,
};

use crate::suite::fixture::{clock, HOME};

const NODE: TableId = TableId::new(1);
const INPUT: SchemaAspectId = SchemaAspectId::new(1);
const DOUBLED: SchemaAspectId = SchemaAspectId::new(2);
const NODES: u64 = 512;

/// The source to cancel from inside the next producer that runs, and how
/// many producers ran.
#[derive(Default)]
struct Settling {
    cancel: Mutex<Option<CancellationSource>>,
    ran: AtomicU64,
}

fn int(value: i64) -> Vec<Value> {
    vec![Value::Int(value)]
}

fn home(settling: &Arc<Settling>) -> Home {
    let told = settling.clone();
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(INPUT, NODE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(DOUBLED, NODE, &[FieldPolicy::Open]))
        .derived(DerivedDecl::tracked(DOUBLED, move |reads, node| {
            told.ran.fetch_add(1, Ordering::SeqCst);
            if let Some(source) = told.cancel.lock().unwrap().take() {
                source.cancel();
            }
            let value = match reads.get(node, INPUT)?.as_deref() {
                Some([Value::Int(value)]) => 2 * value,
                _ => 0,
            };
            Ok(DerivedOutput::Inline(int(value)))
        }))
        .policy(RebacPolicy::new())
        .build()
        .unwrap();
    Home::open(
        RamMedia::new(&RamDisk::new()),
        schema,
        HomeConfig::new(HOME, clock()),
    )
    .unwrap()
    .0
}

/// Every node changed on a branch, while `MAIN` moved on elsewhere.
fn diverged(home: &Home) -> BranchId {
    let create = |count| {
        home.act(MAIN, |tx| {
            (0..count)
                .map(|_| {
                    let node = tx.create(NODE, 0, ScopeKey::DEFAULT)?;
                    tx.put(node, INPUT, int(1))?;
                    Ok(node)
                })
                .collect::<Result<Vec<EntityId>, Error>>()
        })
        .unwrap()
        .0
    };
    let nodes = create(NODES);
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(source, |tx| {
        (nodes.iter()).try_for_each(|&node| tx.put(node, INPUT, int(3)))
    })
    .unwrap();
    create(1);
    source
}

fn preview(
    home: &Home,
    source: BranchId,
    policy: ExecutionRequestPolicy,
    cancel: &CancellationSource,
) -> Result<MergePreview, Error> {
    let work = issue_root_work(policy, unbounded_budget(), cancel.token());
    let answer = home.preview_merge(MAIN, source, &Resolutions::new(), &work);
    assert_eq!(work.checkpoint().is_err(), answer.is_err());
    answer
}

#[test]
fn a_cancel_during_preview_settlement_stops_it_and_returns_the_worker() {
    for policy in [
        ExecutionRequestPolicy::Serial,
        ExecutionRequestPolicy::Automatic(4.try_into().unwrap()),
    ] {
        let settling = Arc::new(Settling::default());
        let home = home(&settling);
        let source = diverged(&home);
        let head = home.branch(MAIN).unwrap().head;
        let cancel = CancellationSource::new();
        *settling.cancel.lock().unwrap() = Some(cancel.clone());
        settling.ran.store(0, Ordering::SeqCst);

        let refused = preview(&home, source, policy, &cancel).unwrap_err();
        assert_eq!(
            refused.interruption(),
            Some(worth_relational::Stop::Execution(ExecutionStop::Cancelled)),
            "{refused:?}"
        );
        let ran = settling.ran.swap(0, Ordering::SeqCst);
        assert!(
            (1..NODES).contains(&ran),
            "{ran} producers ran under {policy:?}"
        );
        assert_eq!(home.branch(MAIN).unwrap().head, head);

        // The thread is back, and the stopped preview left no answer behind.
        let other = CancellationSource::new();
        let shown = preview(&home, source, policy, &other).unwrap();
        assert!(shown.conflicts.is_empty());
        assert!(settling.ran.load(Ordering::SeqCst) >= NODES);
    }
}
