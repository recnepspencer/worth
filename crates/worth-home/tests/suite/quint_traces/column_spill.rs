//! A long field and a long settled output, from their commits to the sweep
//! that reclaims them, as the store of a real home held them.
use std::collections::BTreeSet;

use super::super::fixture::{admit, clock, open, principal, LABEL, LENGTH, NODE, SCOPE};
use super::{int, itf, same_as_committed, string};
use worth_authz::{Ability, FieldPolicy};
use worth_home::{DeleteNote, ForkNote, Home};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, Schema, MAIN, SPILL_THRESHOLD_BYTES,
};
use worth_store::{BlobId, RamDisk, ReclaimLimits};
use worth_value::{InlineBytes, Value};

const COMMITTED: &str = include_str!("../../../../../proofs/quint/store/column_spill_gc.itf.json");
const READER: u64 = 1;
/// The label whose derived output is long.
const SETTLES: &str = "settles";

fn long(fill: u8) -> Vec<u8> {
    vec![fill; SPILL_THRESHOLD_BYTES]
}

/// `LABEL` is `[name: Text]`. `LENGTH` is derived from it: a long field for
/// the label [`SETTLES`], and the name's length for any other.
fn schema() -> Schema {
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(LENGTH, NODE, &[FieldPolicy::Open]))
        .derived(DerivedDecl::new(LENGTH, &[LABEL], |_, inputs| {
            let output = match inputs[0].and_then(|fields| fields.first()) {
                Some(Value::Text(name)) if &**name == SETTLES => {
                    Value::Bytes(InlineBytes::try_new(long(b's')).unwrap())
                }
                Some(Value::Text(name)) => Value::Int(i64::try_from(name.len()).unwrap()),
                _ => Value::Int(0),
            };
            Ok(DerivedOutput::Inline(vec![output]))
        }))
        .build()
        .unwrap()
}

fn fork(home: &Home) -> BranchId {
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

fn named(home: &Home, branch: BranchId, name: String) -> EntityId {
    home.act(branch, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, LABEL, vec![Value::text(name.as_str())])?;
        Ok(node)
    })
    .unwrap()
    .0
}

fn stored(home: &Home) -> BTreeSet<BlobId> {
    home.blobs().blob_ids().into_iter().collect()
}

#[test]
fn a_long_field_and_a_long_settled_output_are_kept_until_nothing_reads_them() {
    let disk = RamDisk::new();
    let reopen = || {
        let home = open(&disk, schema(), &clock());
        admit(&home, principal(READER), SCOPE, &[Ability::Read]);
        home
    };
    let mut home = reopen();
    let [field, output] = [(); 2].map(|()| fork(&home));
    // Blob 1 is the long field of a row, blob 2 the long output a producer
    // settled. Each is known by the one object its commit adds.
    let mut known: Vec<BlobId> = Vec::new();
    let mut states = Vec::new();
    let mut record = |home: &Home, known: &[BlobId], op: &str, blob: i64| {
        let held = stored(home);
        assert!(
            held.iter().all(|id| known.contains(id)),
            "{op}: a stray blob"
        );
        let numbers: Vec<String> = (1..=2)
            .filter(|n| known.get(*n - 1).is_some_and(|id| held.contains(id)))
            .map(|n| int(i64::try_from(n).unwrap()))
            .collect();
        states.push(vec![
            ("op", string(op)),
            ("blob", int(blob)),
            (
                "stored",
                format!("{{ \"#set\": [{}] }}", numbers.join(", ")),
            ),
        ]);
    };
    let sweep = |home: &Home| {
        home.reclaim_blobs(ReclaimLimits::UNBOUNDED).unwrap();
    };

    record(&home, &known, "start", 0);
    let text = String::from_utf8(long(b'f')).unwrap();
    let row = named(&home, field, text.clone());
    known.extend(stored(&home));
    assert_eq!(known.len(), 1, "the long field is one blob");
    record(&home, &known, "commit", 1);
    let settled = named(&home, output, SETTLES.to_owned());
    let first = known[0];
    known.extend(stored(&home).into_iter().filter(|id| *id != first));
    assert_eq!(known.len(), 2, "the long output is one more blob");
    record(&home, &known, "commit", 2);

    home.checkpoint().unwrap();
    record(&home, &known, "checkpoint", 0);
    sweep(&home);
    record(&home, &known, "sweep", 0);
    drop(home);
    disk.crash();
    home = reopen();
    record(&home, &known, "crash", 0);
    sweep(&home);
    record(&home, &known, "sweep", 0);

    let views = [field, output].map(|branch| home.view(branch, principal(READER), None).unwrap());
    record(&home, &known, "pin", 0);
    for (branch, blob) in [(field, 1), (output, 2)] {
        home.delete_branch(branch, None, DeleteNote::None).unwrap();
        record(&home, &known, "delete", blob);
    }
    home.checkpoint().unwrap();
    record(&home, &known, "checkpoint", 0);
    sweep(&home);
    record(&home, &known, "sweep", 0);
    let [of_field, of_output] = &views;
    let read = |view: &worth_relational::ReadView, entity, aspect| {
        let disclosed = view.get(entity, aspect).unwrap().unwrap();
        disclosed.field(0).and_then(|field| field.value()).cloned()
    };
    assert_eq!(read(of_field, row, LABEL), Some(Value::text(text.as_str())));
    record(&home, &known, "read", 1);
    assert_eq!(
        read(of_output, settled, LENGTH),
        Some(Value::Bytes(InlineBytes::try_new(long(b's')).unwrap()))
    );
    record(&home, &known, "read", 2);
    drop(views);
    record(&home, &known, "unpin", 0);
    sweep(&home);
    record(&home, &known, "sweep", 0);
    assert!(stored(&home).is_empty(), "nothing holds either blob");

    same_as_committed("store/column_spill_gc.itf.json", COMMITTED, &itf(&states));
}
