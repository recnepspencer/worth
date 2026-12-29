//! What blob collection leaves behind: the Lean model's homes, replayed, and
//! every version a home reached by random work can still show.

mod readable_versions;

use sha2::{Digest, Sha256};
use worth_authz::{Ability, FieldPolicy};
use worth_home::{DeleteNote, ForkNote, Home};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, EffectIntent, EffectPayload, Error,
    Schema, Tx, MAIN, SPILL_THRESHOLD_BYTES,
};
use worth_store::{BlobId, RamDisk, ReclaimLimits};
use worth_value::{BlobRef, InlineBytes, Value};

use super::field_merge_vectors::lean_vector;
use super::fixture::{admit, clock, open, principal, LABEL, LENGTH as SETTLED, NODE, SCOPE};

const LEAN: &str = include_str!("../../../../proofs/lean/store/BlobLiveSet.lean");
const READER: u64 = 1;
/// Every blob these tests store is this many bytes.
const LENGTH: u64 = 8;

fn schema() -> Schema {
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .build()
        .unwrap()
}

fn home(disk: &RamDisk) -> Home {
    let home = open(disk, schema(), &clock());
    admit(&home, principal(READER), SCOPE, &[Ability::Read]);
    home
}

fn reference(id: BlobId) -> BlobRef {
    BlobRef::new(id.to_bytes(), id.to_bytes(), LENGTH)
}

fn cell(id: BlobId) -> Vec<Value> {
    vec![Value::blob(reference(id))]
}

fn row(tx: &mut Tx, id: BlobId) -> Result<EntityId, Error> {
    let node = tx.create(NODE, 0, SCOPE)?;
    tx.put(node, LABEL, cell(id))?;
    Ok(node)
}

fn send(id: BlobId) -> EffectIntent {
    EffectIntent {
        destination: 3,
        operation: 7,
        payload: EffectPayload::Blob(reference(id)),
        max_sends: None,
    }
}

fn fork(home: &Home, from: BranchId) -> BranchId {
    home.fork(from, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

fn sweep(home: &Home) {
    home.reclaim_blobs(ReclaimLimits::UNBOUNDED).unwrap();
}

#[test]
fn collection_leaves_the_blobs_the_lean_model_says_are_held() {
    let home = home(&RamDisk::new());
    let blobs: Vec<_> = (1..=12u64)
        .map(|n| home.blobs().put(&n.to_be_bytes()).unwrap())
        .collect();
    let blob = |n: usize| blobs[n - 1];
    let kept = || {
        sweep(&home);
        let held = |id: &BlobId| u64::from(home.blobs().contains(*id).unwrap());
        blobs.iter().map(held).collect::<Vec<_>>()
    };

    let node = home.act(MAIN, |tx| row(tx, blob(1))).unwrap().0;
    home.act(MAIN, |tx| tx.put(node, LABEL, cell(blob(2))))
        .unwrap();
    let [side, tagged, viewed, lost] = [(); 4].map(|()| fork(&home, MAIN));
    home.act(MAIN, |tx| tx.put(node, LABEL, cell(blob(3))))
        .unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();

    home.act(side, |tx| {
        tx.enqueue_effect(send(blob(8)));
        row(tx, blob(9))
    })
    .unwrap();
    for (branch, n) in [(tagged, 4), (viewed, 5), (lost, 10)] {
        home.act(branch, |tx| row(tx, blob(n))).unwrap();
    }
    let tag = principal(9);
    let target = home.branch(tagged).unwrap().head();
    home.tag_frontier_expected(tag, None, target).unwrap();
    let view = home.view(viewed, principal(READER), None).unwrap();
    for branch in [tagged, viewed, lost] {
        home.delete_branch(branch, None, DeleteNote::None).unwrap();
    }

    let record = |n: u64| EntityId::new(NODE, n, 0);
    for (n, keep) in [(11, false), (6, true), (7, true)] {
        let id = blob(usize::try_from(n).unwrap());
        home.act(MAIN, |tx| tx.put_record(record(n), cell(id)))
            .unwrap();
        if !keep {
            home.act(MAIN, |tx| tx.delete_record(record(n))).unwrap();
        }
    }
    let records = home.home_records().unwrap();
    home.act(MAIN, |tx| tx.delete_record(record(7))).unwrap();
    let mut found = kept();

    drop((view, records));
    let main = home.branch(MAIN).unwrap().head();
    home.tag_frontier_expected(tag, Some(target), main).unwrap();
    home.act(MAIN, |tx| tx.delete(node)).unwrap();
    found.extend(kept());

    assert_eq!(found, lean_vector(LEAN, "keptVector"));
}

/// The bytes of the model's long blob `n`.
fn long(n: u8) -> Vec<u8> {
    vec![b'0' + n; SPILL_THRESHOLD_BYTES]
}

fn long_text(n: u8) -> Value {
    Value::text(String::from_utf8(long(n)).unwrap())
}

/// `LABEL` is `[name: Text, body]`. A producer settles a long text for
/// each name: blob 3 for `a`, blob 4 for any other.
fn spilling() -> Schema {
    let policies = [FieldPolicy::Open, FieldPolicy::Open];
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &policies))
        .aspect(AspectDecl::fields(SETTLED, NODE, &[FieldPolicy::Open]))
        .derived(DerivedDecl::new(SETTLED, &[LABEL], |_, inputs| {
            let first = matches!(
                inputs[0].and_then(|fields| fields.first()),
                Some(Value::Text(name)) if &**name == "a"
            );
            let settled = long_text(if first { 3 } else { 4 });
            Ok(DerivedOutput::Inline(vec![settled]))
        }))
        .build()
        .unwrap()
}

/// The homes of `storedValueVector`: a branch whose row holds long bytes,
/// then long text in their place, each commit settling a long output.
#[test]
fn collection_keeps_long_fields_and_settled_outputs_until_their_branch_is_deleted() {
    let home = open(&RamDisk::new(), spilling(), &clock());
    let stored = |n: u8| BlobId::from_bytes(Sha256::digest(long(n)).into());
    let kept = || {
        home.checkpoint().unwrap();
        sweep(&home);
        let held = |n: u8| u64::from(home.blobs().contains(stored(n)).unwrap());
        (1..=5).map(held).collect::<Vec<_>>()
    };
    let branch = fork(&home, MAIN);
    let bytes = Value::Bytes(InlineBytes::try_new(long(1)).unwrap());
    let node = home
        .act(branch, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![Value::text("a"), bytes])?;
            Ok(node)
        })
        .unwrap()
        .0;
    home.act(branch, |tx| {
        tx.put(node, LABEL, vec![Value::text("b"), long_text(2)])
    })
    .unwrap();
    assert_eq!(home.blobs().put(&long(5)).unwrap(), stored(5));
    let mut found = kept();
    home.delete_branch(branch, None, DeleteNote::None).unwrap();
    found.extend(kept());
    assert_eq!(found, lean_vector(LEAN, "storedValueVector")[17..]);
}
