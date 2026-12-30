use super::*;
use std::io::Write;
use worth_relational::{aspect_key, put_tree, take_tree, Incoming, Outgoing, RowSpace, Stop};

#[test]
fn published_spills_release_the_original_bytes_and_reread_after_reopen() {
    let schema = Schema::builder()
        .table(MEMBER)
        .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
        .derived(DerivedDecl::tracked(WINNER, |reads, id| {
            Ok(DerivedOutput::Inline(
                reads.get(id, SCORE)?.unwrap().to_vec(),
            ))
        }))
        .build()
        .unwrap();
    let db = Race::new(schema);
    db.genesis.pages.activate(&db.store).unwrap();
    let mut tx = db.begin(&db.genesis, 1);
    let id = tx.create(MEMBER, 0, ScopeKey::DEFAULT).unwrap();
    let text: Arc<str> = "a".repeat(65536).into();
    let retained = Arc::downgrade(&text);
    tx.put(id, SCORE, vec![Value::Text(text)]).unwrap();
    let overlay = db.store.blobs().overlay();
    let prepared = Prepared::seal_tx(
        tx,
        None,
        None,
        ExecutionRequestPolicy::Serial,
        &overlay,
        &|| Ok(worth_value::Timestamp::UNIX_EPOCH),
    )
    .unwrap();
    assert!(overlay.has_overlay_blobs());
    assert!(retained.upgrade().is_some());
    let mut root = (*db.genesis).clone();
    {
        let (delta, snapshot) = prepared.admit_on_root(&root, None).unwrap().unwrap();
        let stamp = Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(1));
        let position = LogPosition { lsn: 1, stamp };
        let preview = apply(&root, &db.schema, &delta, position, snapshot.clone()).unwrap();
        let preview_head = preview.head(MAIN).unwrap();
        let rows = &preview_head.snapshot.rows;
        let at = rows.placement(id).unwrap().unwrap();
        for field in [SCORE, WINNER] {
            let atom = rows.get(&aspect_key(at, id, field)).unwrap().unwrap();
            assert_eq!(atom.cell().unflushed_blobs().count(), 1);
        }
        let mut stage = worth_relational::stage(&root, &db.schema, &delta, snapshot).unwrap();
        assert_eq!(stage.commit, Some(preview_head.id));
        worth_relational::splice(&mut root, &mut stage, position).unwrap();
    }
    let head = root.head(MAIN).unwrap();
    let rows = &head.snapshot.rows;
    let at = rows.placement(id).unwrap().unwrap();
    let check = |rows: &RowSpace| {
        for field in [SCORE, WINNER] {
            let atom = rows.get(&aspect_key(at, id, field)).unwrap().unwrap();
            assert_eq!(atom.cell().unflushed_blobs().count(), 0);
            assert_eq!(
                &*atom.cell().materialize(rows.pages()).unwrap(),
                &[Value::text("a".repeat(65536))]
            );
        }
    };
    // A later decision in this cut can read both images before blob I/O.
    check(rows);
    let _pins = db.store.blobs().flush_spills(&[&overlay], &[]).unwrap();
    drop((overlay, prepared));
    writeln!(
        std::io::stdout(),
        "spill bytes before=65536 after={}",
        retained.upgrade().map_or(0, |s| s.len())
    )
    .unwrap();
    assert!(retained.upgrade().is_none());
    check(rows);
    let mut out = Outgoing::new(&root.pages);
    let wire = put_tree(rows.tree(), &mut out).unwrap();
    let mut input = Incoming::new(&root.pages, out.into_links());
    let reopened = RowSpace::from_tree(take_tree(wire, &mut input).unwrap());
    input.finish().unwrap();
    check(&reopened);
}

#[test]
fn only_a_pinned_checkpoint_releases_shared_write_logs() {
    let db = Race::new(
        Schema::builder()
            .table(MEMBER)
            .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
            .build()
            .unwrap(),
    );
    db.genesis.pages.activate(&db.store).unwrap();
    let root = db.seeded(ScopeKey::DEFAULT, |tx| {
        let row = tx.create(MEMBER, 0, ScopeKey::DEFAULT).unwrap();
        tx.put(row, SCORE, vec![Value::Int(17)]).unwrap();
    });
    let head = root.head(MAIN).unwrap();
    let log = head.writes.clone();
    let resident = log.load().unwrap();
    let bytes = worth_value::encode_column(&*resident).unwrap();
    let held = Arc::downgrade(&resident);
    drop(resident);
    let persist = || {
        let mut out = Outgoing::new(&root.pages);
        put_tree(&root.graph.by_ordinal, &mut out)?;
        Ok::<_, Error>(out.into_links()[0])
    };
    let abandoned = root.pages.flushing(|| {
        persist()?;
        Err::<(), _>(Error::Schema("abandoned"))
    });
    assert!(abandoned.is_err());
    assert!(held.upgrade().is_some());
    let page = root.pages.flushing(persist).unwrap();
    assert!(held.upgrade().is_some());
    let pin = root.pages.pin_root(page).unwrap();
    drop(pin);
    assert!(held.upgrade().is_none());
    let first = log.load().unwrap();
    let second = head.writes.load().unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    assert_eq!(first, second);
    assert_eq!(worth_value::encode_column(&*first).unwrap(), bytes);
}

#[test]
fn the_first_of_a_missing_spill_and_an_overcharge_wins() {
    use worth_exec::{ChargedBytes, ExecutionBudget, ExecutionStop};
    for charge_first in [false, true] {
        let schema = Schema::builder()
            .table(MEMBER)
            .aspect(AspectDecl::field(OWNER, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(SCORE, MEMBER, FieldPolicy::Open))
            .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
            .derived(DerivedDecl::tracked(WINNER, move |reads, id| {
                let changed = reads.get(id, OWNER)?.is_some();
                if changed && charge_first {
                    reads
                        .with_work(|_, work| Ok(work.charge(1 << 30, ChargedBytes::ZERO)?))
                        .unwrap_err();
                }
                let input = reads.get(id, SCORE);
                if changed {
                    assert!(input.is_err());
                    if !charge_first {
                        reads
                            .with_work(|_, work| Ok(work.charge(1 << 30, ChargedBytes::ZERO)?))
                            .unwrap_err();
                    }
                }
                Ok(DerivedOutput::Absent)
            }))
            .build()
            .unwrap();
        let db = Race::new(schema);
        db.genesis.pages.activate(&db.store).unwrap();
        let mut tx = db.begin(&db.genesis, 1);
        let id = tx.create(MEMBER, 0, ScopeKey::DEFAULT).unwrap();
        tx.put(id, SCORE, vec![Value::text("x".repeat(65536))])
            .unwrap();
        // Publish the reference without flushing its private overlay.
        let overlay = db.store.blobs().overlay();
        let prepared = Prepared::seal_tx(
            tx,
            None,
            None,
            ExecutionRequestPolicy::Serial,
            &overlay,
            &|| Ok(worth_value::Timestamp::UNIX_EPOCH),
        )
        .unwrap();
        let (delta, snapshot) = prepared.admit_on_root(&db.genesis, None).unwrap().unwrap();
        let mut root = (*db.genesis).clone();
        let mut stage = worth_relational::stage(&root, &db.schema, &delta, snapshot).unwrap();
        let stamp = Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(1));
        worth_relational::splice(&mut root, &mut stage, LogPosition { lsn: 1, stamp }).unwrap();
        drop((overlay, prepared, stage, delta));
        let mut tx = db.begin(&Arc::new(root), 2);
        tx.put(id, OWNER, vec![Value::Int(1)]).unwrap();
        let budget =
            ExecutionBudget::bounded((1 << 20).try_into().unwrap(), std::num::NonZeroU64::MAX);
        let work = issue_root_work(
            ExecutionRequestPolicy::Serial,
            budget,
            uncancellable_token(),
        );
        let error = worth_relational::settle_unsealed(&mut tx, &work).unwrap_err();
        if charge_first {
            assert_eq!(
                error.interruption(),
                Some(Stop::Execution(ExecutionStop::BudgetExceeded))
            );
        } else {
            assert!(matches!(error, Error::Store(_)), "{error:?}");
        }
    }
}
