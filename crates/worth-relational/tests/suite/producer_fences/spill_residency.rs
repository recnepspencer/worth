use super::*;
use std::io::Write;
use worth_relational::{aspect_key, put_tree, take_tree, Incoming, Outgoing, RowSpace};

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
