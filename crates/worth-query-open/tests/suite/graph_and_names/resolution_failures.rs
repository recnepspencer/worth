//! Arm the failure inside a real tracked callback, immediately around
//! resolution. Neither preparation nor an unrelated field read can satisfy
//! the injection assertions.
use std::sync::{Arc, Mutex};
use worth_authz::{FieldPolicy, RebacPolicy};
use worth_exec::{issue_root_work, CancellationSource, ExecutionRequestPolicy, ExecutionStop};
use worth_home::{ForkNote, Home, HomeConfig};
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::lowering::Value;
use worth_query_decl::ScopeKey;
use worth_query_host::{ChargedBytes, MAIN};
use worth_query_open::RamDisk;
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, NameSpec, NamingScheme, Resolutions,
    ResolvedName, Schema,
};

use crate::suite::fixture::{budget, clock, paired_key, FailingReads, HOME};

const TABLE: TableId = TableId::new(1);
const TARGET: SchemaAspectId = SchemaAspectId::new(1);
const STATE: SchemaAspectId = SchemaAspectId::new(2);
const SCHEME: u32 = 1;

#[derive(Default)]
struct Probe {
    cancel: Option<CancellationSource>,
    spend: u64,
    entered: bool,
    refused: bool,
    fault: bool,
}

fn open(disk: &RamDisk, probe: &Arc<Mutex<Probe>>) -> (Home, FailingReads) {
    let (media, failing) = FailingReads::of(disk);
    let faults = failing.clone();
    let armed = probe.clone();
    let schema = Schema::builder()
        .table(TABLE)
        .naming(NamingScheme::new(SCHEME))
        .aspect(AspectDecl::fields(TARGET, TABLE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(STATE, TABLE, &[FieldPolicy::Open]))
        .derived(DerivedDecl::tracked(STATE, move |reads, id| {
            let input = reads.get(id, TARGET)?;
            let Some([Value::Name(name)]) = input.as_deref() else {
                panic!("missing target");
            };
            let mut probe = armed.lock().unwrap();
            reads.with_work(|_, work| Ok(work.charge(probe.spend, ChargedBytes::ZERO)?))?;
            if let Some(cancel) = probe.cancel.take() {
                cancel.cancel();
            }
            probe.entered = true;
            let mut resolve = || reads.resolve_complete(**name, SCHEME, None);
            let answer = if probe.fault {
                faults.during(resolve)
            } else {
                resolve()
            };
            probe.refused = answer.is_err();
            let live = matches!(answer?, Some(ResolvedName::Exact(found)) if found == id);
            Ok(DerivedOutput::Inline(vec![Value::Bool(live)]))
        }))
        .policy(RebacPolicy::new())
        .build()
        .unwrap();
    // Keep the target's page placement stable so the injected read is cold.
    let config = HomeConfig::new(HOME, clock()).birth_key(paired_key());
    let home = Home::open(media, schema, config).unwrap().0;
    (home, failing)
}

fn create(home: &Home, count: u32) -> (worth_id::EntityId, Value) {
    home.act(MAIN, |tx| {
        let mut last = None;
        for n in 0..count {
            let row = tx.create(TABLE, 0, ScopeKey::DEFAULT)?;
            let name = tx
                .name_entity(row, &NameSpec::new(SCHEME, &n.to_le_bytes()))?
                .0;
            let target = Value::name(name.id());
            tx.put(row, TARGET, vec![target.clone()])?;
            last = Some((row, target));
        }
        Ok(last.unwrap())
    })
    .unwrap()
    .0
}

#[test]
fn cancellation_and_exhaustion_inside_resolution_abort_the_preview() {
    let probe = Arc::default();
    let (home, _) = open(&RamDisk::new(), &probe);
    let (row, _) = create(&home, 1);
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(branch, |tx| {
        let extra = tx.create(TABLE, 0, ScopeKey::DEFAULT)?;
        let name = tx.name_entity(extra, &NameSpec::new(SCHEME, b"other"))?.0;
        tx.put(extra, TARGET, vec![Value::name(name.id())])?;
        tx.put(row, TARGET, vec![Value::name(name.id())])
    })
    .unwrap();
    home.act(MAIN, |tx| {
        let extra = tx.create(TABLE, 1, ScopeKey::DEFAULT)?;
        let name = tx.name_entity(extra, &NameSpec::new(SCHEME, b"main"))?.0;
        tx.put(extra, TARGET, vec![Value::name(name.id())])
    })
    .unwrap();
    let head = home.branch(MAIN).unwrap().head;
    const LIMIT: u64 = 1 << 16;
    let preview = |cancel: bool, spend| {
        let source = CancellationSource::new();
        *probe.lock().unwrap() = Probe {
            cancel: cancel.then(|| source.clone()),
            spend,
            ..Probe::default()
        };
        let work = issue_root_work(
            ExecutionRequestPolicy::Serial,
            budget(LIMIT, 1 << 30),
            source.token(),
        );
        home.preview_merge(MAIN, branch, &Resolutions::new(), &work)
    };
    let error = preview(true, 0).unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(worth_relational::Stop::Execution(ExecutionStop::Cancelled))
    );
    assert!(probe.lock().unwrap().refused);

    // Find the exact remaining allowance without pinning incidental
    // charges before the callback. The next debit belongs to resolution.
    let (mut low, mut high) = (0, LIMIT);
    while low < high {
        let n = low + (high - low).div_ceil(2);
        let _ = preview(false, n);
        if probe.lock().unwrap().entered {
            low = n;
        } else {
            high = n - 1;
        }
    }
    let error = preview(false, low).unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(worth_relational::Stop::Execution(
            ExecutionStop::BudgetExceeded
        ))
    );
    assert!(probe.lock().unwrap().refused);
    assert_eq!(home.branch(MAIN).unwrap().head, head);
    assert!(preview(false, 0).unwrap().conflicts.is_empty());
}

#[test]
fn a_cold_gate_read_fault_aborts_the_commit_without_a_standing() {
    let disk = RamDisk::new();
    let probe = Arc::default();
    let (home, _) = open(&disk, &probe);
    let (row, target) = create(&home, 256);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let (home, failing) = open(&disk, &probe);
    let head = home.branch(MAIN).unwrap().head;
    let change = || {
        home.act(MAIN, |tx| {
            let new = tx.create(TABLE, 1, ScopeKey::DEFAULT)?;
            tx.put(new, TARGET, vec![target.clone()])?;
            Ok(new)
        })
    };
    probe.lock().unwrap().fault = true;
    let error = change().unwrap_err();
    assert!(failing.refused() > 0);
    assert!(
        matches!(error, worth_relational::Error::Store(_)),
        "{error:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head, head);
    probe.lock().unwrap().fault = false;
    assert_ne!(change().unwrap().0, row);
}
