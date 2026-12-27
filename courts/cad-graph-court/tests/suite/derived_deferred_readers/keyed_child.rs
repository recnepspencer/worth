//! A keyed child whose reads could not be checked keeps its key and payload
//! while it is deferred, so waking it runs the child and not its root.
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use super::*;
use worth_value::InlineBytes;

const FIT: TableId = TableId::new(23);
const FITTED: SchemaAspectId = SchemaAspectId::new(118);
const LOAD: SchemaAspectId = SchemaAspectId::new(119);
const KEY: [u8; 3] = [7, 8, 9];
const PAYLOAD: i64 = 1_000;

/// What a child was handed, or `None` for the root's own callback.
type Runs = Arc<Mutex<Vec<Option<(Vec<u8>, Vec<u8>)>>>>;

/// An item naming a source settles one row with it through a keyed child:
/// the source's doubled value, or the fallback's while that is zero.
fn fits(runs: &Runs) -> Schema {
    let (roots, children) = (runs.clone(), runs.clone());
    let open = [FieldPolicy::Open];
    let mut builder = (Schema::builder().table(ITEM).table(FIT).table(OWNED.owner))
        .policy(OWNED.inherited(RebacPolicy::new()));
    builder = OWNED.declare(builder);
    for aspect in [VALUE, SOURCE, FALLBACK, DOUBLED, FITTED] {
        builder = builder.aspect(AspectDecl::fields(aspect, ITEM, &open));
    }
    let settle = DerivedDecl::tracked(FITTED, move |reads, item| {
        if reads.follow(item, SOURCE, 0)?.is_some() {
            roots.lock().unwrap().push(None);
            let payload = InlineBytes::try_new(PAYLOAD.to_le_bytes()).unwrap();
            reads.spawn_child(InlineBytes::try_new(KEY).unwrap(), payload)?;
        }
        Ok(DerivedOutput::Absent)
    })
    .with_children(move |reads, item, key, payload| {
        let handed = (key.to_vec(), payload.to_vec());
        children.lock().unwrap().push(Some(handed));
        let source = reads.follow(item, SOURCE, 0)?.unwrap_or(item);
        let mut load = int_of(reads.get(source, DOUBLED)?.as_deref());
        if load == 0 {
            let fallback = reads.follow(item, FALLBACK, 0)?.unwrap_or(item);
            load = int_of(reads.get(fallback, VALUE)?.as_deref());
        }
        load += i64::from_le_bytes(payload.try_into().unwrap());
        let key = InlineBytes::try_new(key).unwrap();
        let witnesses = BTreeSet::from([source]);
        reads.emit_witnessed(FIT, key, vec![(LOAD, int(load))], witnesses)?;
        Ok(DerivedOutput::Absent)
    });
    builder
        .aspect(AspectDecl::fields(LOAD, FIT, &open))
        .derived(DerivedDecl::tracked(DOUBLED, |reads, item| {
            let value = int_of(reads.get(item, VALUE)?.as_deref());
            Ok(DerivedOutput::Inline(int(value * 2)))
        }))
        .derived(settle.emits(FIT).witnessed_rows())
        .build()
        .expect("the fit schema is valid")
}

fn load(home: &Home) -> Result<i64, Error> {
    let rows = home.view(MAIN, READER, None)?.entities(FIT, None)?;
    assert_eq!(rows.len(), 1, "one settled row");
    read(home, rows[0], LOAD)
}

#[test]
fn a_woken_keyed_child_runs_with_the_key_and_payload_it_was_spawned_with() {
    let directory = directory("keyed-child");
    let runs = Runs::default();
    let (home, source, ..) = reopen_damaged_with(&directory, || fits(&runs), |home, _| load(home));
    let child = Some((KEY.to_vec(), PAYLOAD.to_le_bytes().to_vec()));
    runs.lock().unwrap().clear();
    assert_eq!(load(&home).unwrap(), 7 + PAYLOAD);
    // The commit cannot check the child's fallback read, so it defers the
    // child; the source's doubled value then wakes it, and it no longer
    // reads the damaged page.
    home.act(MAIN, |tx| tx.put(source, VALUE, int(5)))
        .expect("the commit settles without the damaged page");
    assert_eq!(load(&home).unwrap(), 10 + PAYLOAD);
    let woken = std::mem::take(&mut *runs.lock().unwrap());
    assert!(
        !woken.is_empty() && woken.iter().all(|run| *run == child),
        "{woken:?}"
    );
    // Woken as itself, the child still answers to its root.
    home.act(MAIN, |tx| tx.put(source, VALUE, int(6))).unwrap();
    assert_eq!(load(&home).unwrap(), 12 + PAYLOAD);
    assert_eq!(*runs.lock().unwrap(), [child]);
}
