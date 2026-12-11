//! References remain readable through every retained root and across handoff.

use std::sync::Arc;
use worth_authz::{Ability, DisclosedOptional, FieldPolicy};
use worth_relational::{
    no_note, no_record, AspectDecl, DurabilityPolicy, EffectIntent, EffectPayload, Error, Home,
    Schema, MAIN,
};
use worth_store::{BlobId, RamDisk, ReclaimLimits};
use worth_value::{BlobRef, Value};

use super::fixture::{admit, clock, config, open, principal, LABEL, LENGTH, NODE, SCOPE};
use super::gates::{spawn, Gate, Gated, GatedMedia};

fn schema() -> Schema {
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .build()
        .unwrap()
}

fn reference(id: BlobId) -> Value {
    Value::blob(BlobRef::new(id.to_bytes(), id.to_bytes(), 1))
}

fn sweep(home: &Home) -> u64 {
    home.reclaim_blobs(ReclaimLimits::UNBOUNDED)
        .unwrap()
        .objects_removed
}

#[test]
fn a_transaction_view_outlives_its_transaction_and_the_last_branch() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let who = principal(1);
    admit(&home, who, SCOPE, &[Ability::Read]);
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let blobs = home.store().blobs();
    let id = blobs.put(b"a").unwrap();
    let node = home
        .act(branch, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![reference(id)])?;
            Ok(node)
        })
        .unwrap()
        .0;
    let tx = home.begin(branch, Some(who)).unwrap();
    let view = tx.view().unwrap();
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();
    drop(tx);
    let kept = view.clone();
    drop(view);
    assert_eq!(home.census().unwrap().pinned_snapshots, 1);
    let removed = sweep(&home);
    let (_, fields) = kept.fields(node, &[LABEL]).unwrap().unwrap();
    assert!(
        matches!(&fields[..], [DisclosedOptional::Present(cell)] if cell.as_ref() == [reference(id)])
    );
    assert_eq!(blobs.read_all(id).unwrap(), b"a");
    assert_eq!(removed, 0);
    drop(kept);
    assert_eq!(sweep(&home), 1);
}

#[test]
fn a_pinned_record_keeps_its_bytes_after_the_current_record_is_deleted() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let key = principal(2);
    let blobs = home.store().blobs();
    let id = blobs.put(b"r").unwrap();
    home.act(MAIN, |tx| tx.put_record(key, vec![reference(id)]))
        .unwrap();
    let records = home.home_records().unwrap();
    home.act(MAIN, |tx| tx.delete_record(key)).unwrap();
    assert_eq!(home.census().unwrap().pinned_snapshots, 1);
    let removed = sweep(&home);
    assert_eq!(records.get(key).unwrap(), Some(vec![reference(id)]));
    assert_eq!(blobs.read_all(id).unwrap(), b"r");
    assert_eq!(removed, 0);
    drop(records);
    assert_eq!(sweep(&home), 1);
}

#[test]
fn a_refused_finish_during_close_preserves_the_acknowledged_prefix_on_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let who = principal(3);
    let mut upload = home.begin_upload(who).unwrap();
    upload.push(&vec![7; 65536]).unwrap();
    upload.flush().unwrap();
    let ticket = upload.lease();
    assert!(home.close(no_record).is_err());
    assert!(matches!(upload.commit(), Err(Error::HomeClosed)));
    home.close(no_record).unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    sweep(&home);
    let mut resumed = home.resume_upload(who, ticket).unwrap();
    assert_eq!(resumed.durable_len(), 65536);
    resumed.push(b"!").unwrap();
    assert_eq!(resumed.commit().unwrap(), ticket);
    let blobs = home.store().blobs();
    assert_eq!(
        blobs.read_all(blobs.blob_ids()[0]).unwrap(),
        [vec![7; 65536], vec![b'!']].concat()
    );
}

#[test]
fn a_write_after_the_checkpoint_cut_preserves_new_references_without_stalling_collection() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::PageWrite, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let blobs = home.store().blobs();
    let garbage = blobs.put(b"x").unwrap();
    let retained = blobs.put(b"y").unwrap();
    let transient = blobs.put(b"z").unwrap();
    let branch = blobs.put(b"b").unwrap();
    let effect = blobs.put(b"e").unwrap();
    let key = principal(4);
    home.act(MAIN, |tx| tx.put_record(key, vec![Value::Int(1)]))
        .unwrap();
    gate.arm();
    let collecting = {
        let home = home.clone();
        spawn(move || sweep(&home))
    };
    gate.await_parked();
    home.act(MAIN, |tx| tx.put_record(key, vec![reference(transient)]))
        .unwrap();
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, LABEL, vec![reference(branch)])?;
        tx.enqueue_effect(EffectIntent {
            destination: 3,
            operation: 7,
            payload: EffectPayload::Blob(BlobRef::new(effect.to_bytes(), effect.to_bytes(), 1)),
        });
        tx.put_record(key, vec![reference(retained)])
    })
    .unwrap();
    gate.release();
    assert_eq!(collecting.finish("collection despite publication"), 1);
    assert!(!blobs.contains(garbage).unwrap());
    assert_eq!(blobs.read_all(retained).unwrap(), b"y");
    assert_eq!(blobs.read_all(transient).unwrap(), b"z");
    assert_eq!(blobs.read_all(branch).unwrap(), b"b");
    assert_eq!(blobs.read_all(effect).unwrap(), b"e");
    assert_eq!(sweep(&home), 1);
}

#[test]
fn power_loss_during_the_upload_handoff_recovers_the_flushed_prefix() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::WalSync, &gate);
    let home = Home::open_shared(media.clone(), schema(), config(&clock()))
        .unwrap()
        .0;
    let who = principal(5);
    let mut upload = home.begin_upload(who).unwrap();
    let ticket = upload.lease();
    upload.push(&vec![9; 65536]).unwrap();
    upload.flush().unwrap();
    upload.push(b"volatile").unwrap();
    gate.arm();
    let finishing = spawn(move || upload.commit());
    gate.await_parked();
    media.power_loss(&disk);
    gate.release();
    assert!(finishing.finish("interrupted ticket publication").is_err());
    drop(home);
    drop(media);
    let home = open(&disk, schema(), &clock());
    sweep(&home);
    let resumed = home.resume_upload(who, ticket).unwrap();
    assert_eq!(resumed.durable_len(), 65536);
    assert_eq!(resumed.commit().unwrap(), ticket);
    let blobs = home.store().blobs();
    assert_eq!(blobs.read_all(blobs.blob_ids()[0]).unwrap(), vec![9; 65536]);
}

#[test]
fn a_refused_field_write_leaves_the_same_ticket_available_in_the_draft() {
    let schema = Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(LENGTH, NODE, &[FieldPolicy::Open; 2]))
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let who = principal(6);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    let mut upload = home.begin_upload(who).unwrap();
    upload.push(b"retry").unwrap();
    let ticket = upload.commit().unwrap();
    let mut tx = home.begin(MAIN, Some(who)).unwrap();
    let node = tx.create(NODE, 0, SCOPE).unwrap();
    assert!(matches!(
        tx.bind_blob(node, LENGTH, ticket),
        Err(Error::Shape { .. })
    ));
    tx.bind_blob(node, LABEL, ticket).unwrap();
    home.commit(tx, None).into_result().unwrap();
    assert!(home.abort_upload(who, ticket).is_err());
    assert_eq!(sweep(&home), 0);
}

#[test]
fn a_tag_in_the_wal_suffix_keeps_its_target_and_ancestors_after_branch_deletion() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::PageWrite, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
        .unwrap();
    let blobs = home.store().blobs();
    let first = blobs.put(b"a").unwrap();
    let next = blobs.put(b"b").unwrap();
    let garbage = blobs.put(b"x").unwrap();
    let node = home
        .act(branch, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![reference(first)])?;
            Ok(node)
        })
        .unwrap()
        .0;
    home.act(branch, |tx| tx.put(node, LABEL, vec![reference(next)]))
        .unwrap();
    let target = home.branch(branch).unwrap().head();
    home.delete_branch::<Error>(branch, None, |_| Ok(()))
        .unwrap();

    gate.arm();
    let collecting = {
        let home = home.clone();
        spawn(move || sweep(&home))
    };
    gate.await_parked();
    let tag = principal(7);
    home.tag_frontier_expected(tag, None, target).unwrap();
    // A second tag names a commit that only the post-cut graph contains.
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, LABEL, vec![Value::Int(1)])
    })
    .unwrap();
    let current = home.branch(MAIN).unwrap().head();
    home.tag_frontier_expected(principal(8), None, current)
        .unwrap();
    gate.release();
    let removed = collecting.finish("collection with a new tag");
    assert_eq!(home.tag(tag).unwrap(), Some(target));
    assert_eq!(blobs.read_all(next).unwrap(), b"b");
    assert_eq!(blobs.read_all(first).unwrap(), b"a");
    assert_eq!(removed, 1);
    assert!(!blobs.contains(garbage).unwrap());
    assert_eq!(sweep(&home), 0);
    home.tag_frontier_expected(tag, Some(target), current)
        .unwrap();
    assert_eq!(sweep(&home), 2);
}
