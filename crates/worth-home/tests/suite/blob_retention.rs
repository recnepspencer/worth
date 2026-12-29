//! References remain readable through every retained root and across handoff.

mod archive;
mod backup;
mod interrupted_recovery;
mod replica;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_authz::{Ability, DisclosedOptional, FieldPolicy};
use worth_home::{ForkNote, Home};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{
    AspectDecl, DurabilityPolicy, EffectIntent, EffectPayload, Error, Schema, MAIN,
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

fn gated_home(disk: &RamDisk, gate: &Arc<Gate>) -> Home {
    let media = GatedMedia::new(disk, Gated::PageWrite, gate);
    Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0
}
fn reference(id: BlobId) -> Value {
    Value::blob(BlobRef::new(id.to_bytes(), id.to_bytes(), 1))
}
fn insert_blob(home: &Home, branch: BranchId, id: BlobId) -> (EntityId, CommitId) {
    let len = home.blobs().reader(id).unwrap().len();
    let blob = BlobRef::new(id.to_bytes(), id.to_bytes(), len);
    let (node, receipt) = home
        .act(branch, |tx| {
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![Value::blob(blob)])?;
            Ok(node)
        })
        .unwrap();
    (node, receipt.commit().unwrap())
}
fn sweep(home: &Home) -> u64 {
    home.reclaim_blobs(ReclaimLimits::UNBOUNDED)
        .unwrap()
        .report
        .objects_removed
}

#[test]
fn a_transaction_view_outlives_its_transaction_and_the_last_branch() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let who = principal(1);
    admit(&home, who, SCOPE, &[Ability::Read]);
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let blobs = home.blobs();
    let id = blobs.put(b"a").unwrap();
    let (node, _) = insert_blob(&home, branch, id);
    let tx = home.begin(branch, Some(who.into())).unwrap();
    let view = tx.view().unwrap();
    home.delete_branch(branch, None, worth_home::DeleteNote::None)
        .unwrap();
    drop(tx);
    let kept = view.revision(view.commit()).unwrap();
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
    let blobs = home.blobs();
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
    assert!(home.close().is_err());
    assert!(matches!(upload.commit(), Err(Error::HomeClosed)));
    home.close().unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    sweep(&home);
    let mut resumed = home.resume_upload(who, ticket).unwrap();
    assert_eq!(resumed.durable_len(), 65536);
    resumed.push(b"!").unwrap();
    assert_eq!(resumed.commit().unwrap(), ticket);
    let blobs = home.blobs();
    assert_eq!(
        blobs.read_all(blobs.blob_ids()[0]).unwrap(),
        [vec![7; 65536], vec![b'!']].concat()
    );
}

#[test]
fn a_write_after_the_checkpoint_cut_preserves_new_references_without_stalling_collection() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let home = gated_home(&disk, &gate);
    let blobs = home.blobs();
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
            max_sends: None,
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
    let blobs = home.blobs();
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
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::WalSync, &gate);
    let home = Home::open_shared(media, schema, config(&clock()))
        .unwrap()
        .0;
    let who = principal(6);
    admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
    let mut upload = home.begin_upload(who).unwrap();
    upload.push(b"retry").unwrap();
    let ticket = upload.commit().unwrap();
    let mut tx = home.begin(MAIN, Some(who.into())).unwrap();
    let node = tx.create(NODE, 0, SCOPE).unwrap();
    assert!(matches!(
        tx.bind_blob(node, LENGTH, ticket),
        Err(Error::Shape { .. })
    ));
    tx.bind_blob(node, LABEL, ticket).unwrap();
    gate.arm();
    let committing = {
        let home = home.clone();
        spawn(move || home.commit(tx).into_result())
    };
    gate.await_parked();
    let sessions = home.census().unwrap().sessions;
    gate.release();
    committing.finish("publish the attachment").unwrap();
    assert_eq!(
        sessions, 1,
        "the sealed transaction still holds its session"
    );
    assert_eq!(home.census().unwrap().sessions, 0);
    assert!(home.abort_upload(who, ticket).is_err());
    assert_eq!(sweep(&home), 0);
}

fn contents(home: &Home) -> BTreeMap<BlobId, Vec<u8>> {
    let blobs = home.blobs();
    blobs
        .blob_ids()
        .into_iter()
        .map(|id| (id, blobs.read_all(id).unwrap()))
        .collect()
}

fn tag_during_sweep(home: &Home, gate: &Gate, target: CommitId, concurrent: bool) -> CommitId {
    let collecting = concurrent.then(|| {
        gate.arm();
        let home = home.clone();
        let running = spawn(move || sweep(&home));
        gate.await_parked();
        running
    });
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
    let removed = match collecting {
        Some(running) => {
            gate.release();
            running.finish("collection with a new tag")
        }
        None => sweep(home),
    };
    assert_eq!(home.tag(tag).unwrap(), Some(target));
    assert_eq!(removed, 1);
    current
}

fn tagged_history(concurrent: bool) -> BTreeMap<BlobId, Vec<u8>> {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let home = gated_home(&disk, &gate);
    let genesis = home.branch(MAIN).unwrap().head();
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let blobs = home.blobs();
    let first = blobs.put(b"a").unwrap();
    let next = blobs.put(b"b").unwrap();
    let garbage = blobs.put(b"x").unwrap();
    let (node, parent) = insert_blob(&home, branch, first);
    home.act(branch, |tx| tx.put(node, LABEL, vec![reference(next)]))
        .unwrap();
    let target = home.branch(branch).unwrap().head();
    home.delete_branch(branch, None, worth_home::DeleteNote::None)
        .unwrap();

    let tag = principal(7);
    let current = tag_during_sweep(&home, &gate, target, concurrent);
    assert_eq!(blobs.read_all(next).unwrap(), b"b");
    assert_eq!(blobs.read_all(first).unwrap(), b"a");
    assert!(!blobs.contains(garbage).unwrap());
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    assert_eq!(home.tag(tag).unwrap(), Some(target));
    let survivors = contents(&home);
    assert_eq!(
        survivors,
        BTreeMap::from([(first, b"a".to_vec()), (next, b"b".to_vec())])
    );
    let inventory = home
        .with_checkpoint_inventory(|_, _, ids, commits| {
            assert_eq!(*commits, BTreeSet::from([genesis, parent, target, current]));
            Ok(ids.clone())
        })
        .unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    assert_eq!(sweep(&home), 0);
    assert_eq!(inventory, survivors.keys().copied().collect());
    assert_eq!(contents(&home), survivors);
    home.tag_frontier_expected(tag, Some(target), current)
        .unwrap();
    assert_eq!(sweep(&home), 2);
    survivors
}

#[test]
fn a_tag_in_the_wal_suffix_keeps_the_same_deleted_history_as_a_quiescent_checkpoint() {
    assert_eq!(tagged_history(true), tagged_history(false));
}

#[test]
fn checkpoint_inventory_excludes_reader_only_history_and_writes_after_the_cut() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let home = gated_home(&disk, &gate);
    let genesis = home.branch(MAIN).unwrap().head();
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let blobs = home.blobs();
    let (old, record, late) = (
        blobs.put(b"o").unwrap(),
        blobs.put(b"r").unwrap(),
        blobs.put(b"l").unwrap(),
    );
    insert_blob(&home, branch, old);
    let reader = home.begin(branch, None).unwrap();
    home.delete_branch(branch, None, worth_home::DeleteNote::None)
        .unwrap();
    let key = principal(9);
    let (_, cut) = home
        .act(MAIN, |tx| tx.put_record(key, vec![reference(record)]))
        .unwrap();
    gate.arm();
    let checkpoint = {
        let home = home.clone();
        spawn(move || {
            home.with_checkpoint_inventory(|lsn, pin, ids, commits| {
                pin.read(pin.root())?;
                let bytes = home.blobs().read_all(record)?;
                Ok((lsn, ids.clone(), commits.clone(), bytes))
            })
        })
    };
    gate.await_parked();
    home.act(MAIN, |tx| {
        tx.delete_record(key)?;
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, LABEL, vec![reference(late)])
    })
    .unwrap();
    gate.release();
    let (lsn, ids, commits, bytes) = checkpoint
        .finish("checkpoint with a concurrent write")
        .unwrap();
    assert_eq!(lsn, cut.lsn());
    assert_eq!(ids, BTreeSet::from([record]));
    assert_eq!(commits, BTreeSet::from([genesis]));
    assert_eq!(bytes, b"r");
    assert_eq!(sweep(&home), 1);
    assert_eq!(blobs.read_all(old).unwrap(), b"o");
    assert_eq!(blobs.read_all(late).unwrap(), b"l");
    drop(reader);
    assert_eq!(sweep(&home), 1);
}
