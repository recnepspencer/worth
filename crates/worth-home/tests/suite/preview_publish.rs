//! Fenced `CommitPreview::publish` commits an already-settled preview without
//! re-running settlement when `(head, authority, policy)` stands unchanged,
//! refuses cleanly when head or authority moved, and non-blocking `memo_put_batch`
//! avoids fsyncs while staying crash-safe.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, RebacPolicy, Rights};
use worth_home::CommitOutcome;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Error, Schema, MAIN};
use worth_store::RamDisk;
use worth_value::{RawBytes, Value};

use super::fixture::{clock, open, principal, text, SCOPE};

const ITEM: TableId = TableId::new(30);
const INPUT: SchemaAspectId = SchemaAspectId::new(1);
const MESH: SchemaAspectId = SchemaAspectId::new(2);
const MEMO_ASPECT: SchemaAspectId = SchemaAspectId::new(9);

fn counted_schema(calls: Arc<AtomicUsize>) -> Schema {
    let build_mesh = DerivedDecl::tracked(MESH, move |reads, entity| {
        calls.fetch_add(1, Ordering::SeqCst);
        let seed = match reads.get(entity, INPUT)?.and_then(|v| v.first().cloned()) {
            Some(Value::Int(n)) => u8::try_from(n.rem_euclid(251)).unwrap(),
            _ => 0,
        };
        // > 16 KiB so the derived output spills into the preview overlay blob store.
        let bytes = vec![seed; 24 << 10];
        Ok(DerivedOutput::Inline(vec![Value::Bytes(
            RawBytes::try_new(bytes).unwrap(),
        )]))
    });
    Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::field(INPUT, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(MESH, ITEM, FieldPolicy::Open))
        .policy(RebacPolicy::new())
        .derived(build_mesh)
        .build()
        .unwrap()
}

fn seed_reader(home: &worth_home::Home, reader: EntityId) {
    home.act(MAIN, |tx| {
        tx.set_principal(reader, true)?;
        tx.grant(&Grant::allow(
            EntityId::new(TableId::new(91), 1, 0),
            reader,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(SCOPE),
        ))?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn commit_preview_publish_settles_once_and_survives_crash_reopen() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, counted_schema(calls.clone()), &clock());
    let reader = principal(1);
    seed_reader(&home, reader);

    let before = home.media_counters();
    let mut tx = home.begin(MAIN, None).unwrap();
    let item = tx.create(ITEM, 0, SCOPE).unwrap();
    tx.put(item, INPUT, vec![Value::Int(7)]).unwrap();
    let preview = home.preview_commit(tx).unwrap();

    assert_eq!(calls.load(Ordering::SeqCst), 1, "preview settles once");
    assert_eq!(home.media_counters().writes, before.writes);
    assert_eq!(home.media_counters().full_syncs, before.full_syncs);

    let expected = Value::Bytes(RawBytes::try_new(vec![7; 24 << 10]).unwrap());
    let preview_view = preview.view(reader).unwrap();
    assert_eq!(
        preview_view
            .get(item, MESH)
            .unwrap()
            .unwrap()
            .field(0)
            .and_then(|f| f.value()),
        Some(&expected)
    );
    drop(preview_view);

    let outcome = preview.publish();
    assert!(
        matches!(outcome, CommitOutcome::Committed(_)),
        "expected Committed, got {outcome:?}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "publish must reuse settled preview without re-running producers"
    );

    let live = home.view(MAIN, reader, None).unwrap();
    assert_eq!(
        live.get(item, MESH)
            .unwrap()
            .unwrap()
            .field(0)
            .and_then(|f| f.value()),
        Some(&expected)
    );
    drop(live);

    // Simulate power loss after strict commit; both row and spilled derived blob survive.
    drop(home);
    disk.crash();
    let reopened = open(&disk, counted_schema(calls.clone()), &clock());
    let after = reopened.view(MAIN, reader, None).unwrap();
    assert_eq!(
        after
            .get(item, MESH)
            .unwrap()
            .unwrap()
            .field(0)
            .and_then(|f| f.value()),
        Some(&expected)
    );
}

#[test]
fn commit_preview_publish_refuses_stale_head_without_resettling() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, counted_schema(calls.clone()), &clock());
    let reader = principal(1);
    seed_reader(&home, reader);

    let mut tx = home.begin(MAIN, None).unwrap();
    let previewed = tx.create(ITEM, 0, SCOPE).unwrap();
    tx.put(previewed, INPUT, vec![Value::Int(11)]).unwrap();
    let preview = home.preview_commit(tx).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Another commit moves MAIN head before preview.publish().
    let (racer, _) = home
        .act(MAIN, |tx| {
            let row = tx.create(ITEM, 0, SCOPE)?;
            tx.put(row, INPUT, vec![Value::Int(22)])?;
            Ok(row)
        })
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    let outcome = preview.publish();
    assert!(
        matches!(
            outcome,
            CommitOutcome::ProvenNoEffect(Error::HeadMoved { .. } | Error::Conflict(..))
        ),
        "expected stale refusal, got {outcome:?}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "stale preview refusal must not re-run settlement"
    );

    let view = home.view(MAIN, reader, None).unwrap();
    assert!(view.get(racer, INPUT).unwrap().is_some());
    assert!(view.get(previewed, INPUT).unwrap().is_none());
}

#[test]
fn commit_preview_publish_refuses_authority_change_without_resettling() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, counted_schema(calls.clone()), &clock());
    let reader = principal(1);
    let actor = principal(5);
    let grant_id = EntityId::new(TableId::new(91), 5, 0);
    seed_reader(&home, reader);

    let (seed, _) = home
        .act(MAIN, |tx| {
            let row = tx.create(ITEM, 0, SCOPE)?;
            tx.put(row, INPUT, vec![Value::Int(1)])?;
            tx.set_principal(actor, true)?;
            tx.grant(&Grant::allow(
                grant_id,
                actor,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(SCOPE),
            ))?;
            tx.grant(&Grant::allow(
                EntityId::new(TableId::new(91), 6, 0),
                actor,
                Rights::of(&[Ability::Read, Ability::Commit]),
                GrantTarget::Branch(MAIN),
            ))?;
            Ok(row)
        })
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
    tx.put(seed, INPUT, vec![Value::Int(9)]).unwrap();
    let preview = home.preview_commit(tx).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    // Revoke the actor's grant before publish().
    home.act(MAIN, |tx| {
        tx.revoke(GrantTarget::Scope(SCOPE), grant_id)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    let outcome = preview.publish();
    assert!(
        matches!(
            outcome,
            CommitOutcome::ProvenNoEffect(Error::Conflict(..) | Error::HeadMoved { .. })
        ),
        "expected authority refusal, got {outcome:?}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "authority-changed refusal must not re-run settlement"
    );

    let view = home.view(MAIN, reader, None).unwrap();
    assert_eq!(
        view.get(seed, INPUT)
            .unwrap()
            .unwrap()
            .field(0)
            .and_then(|f| f.value()),
        Some(&Value::Int(1))
    );
}

#[test]
fn memo_put_batch_avoids_fsyncs_misses_on_crash_and_survives_close() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open(&disk, counted_schema(calls.clone()), &clock());
    let reader = principal(1);
    seed_reader(&home, reader);
    let (item, _) = home
        .act(MAIN, |tx| {
            let row = tx.create(ITEM, 0, SCOPE)?;
            tx.put(row, INPUT, vec![Value::Int(3)])?;
            Ok(row)
        })
        .unwrap();

    let before = home.media_counters();
    let slot_a = principal(10);
    let slot_b = principal(11);
    home.memo_put_batch(
        MEMO_ASPECT,
        &[
            (slot_a, Some(vec![text("cached-a")])),
            (slot_b, Some(vec![text("cached-b")])),
        ],
    )
    .unwrap();
    let after = home.media_counters();

    assert_eq!(
        after.full_syncs, before.full_syncs,
        "inline memo_put_batch must burn zero full_syncs"
    );
    assert_eq!(
        after.atomic_replaces, before.atomic_replaces,
        "inline memo_put_batch must perform zero atomic_replaces"
    );
    assert_eq!(
        home.memo(slot_a, MEMO_ASPECT, |_| true).unwrap(),
        Some(vec![text("cached-a")])
    );
    assert_eq!(
        home.memo(slot_b, MEMO_ASPECT, |_| true).unwrap(),
        Some(vec![text("cached-b")])
    );

    // Power-loss crash before any real commit drops un-fsynced memos cleanly without hurting domain data.
    drop(home);
    disk.crash();
    let home = open(&disk, counted_schema(calls.clone()), &clock());
    let view = home.view(MAIN, reader, None).unwrap();
    assert_eq!(
        view.get(item, INPUT)
            .unwrap()
            .unwrap()
            .field(0)
            .and_then(|f| f.value()),
        Some(&Value::Int(3))
    );
    drop(view);
    assert_eq!(home.memo(slot_a, MEMO_ASPECT, |_| true).unwrap(), None);

    // Writing a memo followed by clean close() persists it durably.
    home.memo_put(slot_a, MEMO_ASPECT, Some(vec![text("saved-on-close")]))
        .unwrap();
    home.close().unwrap();
    drop(home);
    let reopened = open(&disk, counted_schema(calls), &clock());
    assert_eq!(
        reopened.memo(slot_a, MEMO_ASPECT, |_| true).unwrap(),
        Some(vec![text("saved-on-close")])
    );
}

#[test]
fn preview_and_recovery_admit_many_individually_bounded_emissions() {
    const CHILD: TableId = TableId::new(31);
    const DATA: SchemaAspectId = SchemaAspectId::new(3);
    // 16 producers x 8 rows x 4096 fields, once in the writes and once
    // in the settlements. The two copies alone spend 2^20 items, before
    // counting the ordered targets and the nested row and aspect maps.
    const WIDTH: usize = 4096;
    let schema = || {
        let emit = DerivedDecl::tracked(MESH, |reads, _| {
            for key in 0..8 {
                reads.emit(
                    CHILD,
                    worth_value::RawBytes::try_new(vec![key]).unwrap(),
                    vec![(DATA, vec![Value::Bool(key == 7); WIDTH])],
                )?;
            }
            Ok(DerivedOutput::Absent)
        });
        Schema::builder()
            .table(ITEM)
            .table(CHILD)
            .aspect(AspectDecl::field(INPUT, ITEM, FieldPolicy::Open))
            .aspect(AspectDecl::field(MESH, ITEM, FieldPolicy::Open))
            .aspect(AspectDecl::fields(
                DATA,
                CHILD,
                &vec![FieldPolicy::Open; WIDTH],
            ))
            .derived(emit.emits(CHILD))
            .build()
            .unwrap()
    };
    let disk = RamDisk::new();
    let reader = principal(1);
    let home = open(&disk, schema(), &clock());
    seed_reader(&home, reader);
    let mut tx = home.begin(MAIN, None).unwrap();
    for n in 0..16 {
        let item = tx.create(ITEM, 0, SCOPE).unwrap();
        tx.put(item, INPUT, vec![Value::Int(n)]).unwrap();
    }
    let preview = home.preview_commit(tx).unwrap();
    let rows = preview.view(reader).unwrap().entities(CHILD, None).unwrap();
    assert_eq!(rows.len(), 128);
    preview.publish().into_result().unwrap();
    drop(home);
    disk.crash();
    let reopened = open(&disk, schema(), &clock());
    let after = reopened.view(MAIN, reader, None).unwrap();
    assert_eq!(after.entities(CHILD, None).unwrap(), rows);
    assert_eq!(
        rows.iter()
            .filter(|&&id| {
                let data = after.get(id, DATA).unwrap().unwrap();
                data.field(WIDTH - 1).unwrap().value() == Some(&Value::Bool(true))
            })
            .count(),
        16
    );
}
