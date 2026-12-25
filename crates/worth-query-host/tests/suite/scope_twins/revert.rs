use super::*;

#[test]
fn hidden_link_and_sensitive_dispute_have_identical_release_and_wakes() {
    let twin = |different| {
        let w = world();
        let live = w
            .reader
            .live(FromCode { least: 1 }, Pace::immediate())
            .unwrap();
        let events = Arc::new(AtomicU64::new(0));
        let seen = events.clone();
        live.on_dirty(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        let mut view = Held::new(live);
        view.poll();
        let row = w.hidden[0];
        act(&w.editor, |d| {
            d.set(row, Item::RISK, 9)?;
            if different {
                d.relate::<Links>(row, w.hidden[2])?;
            }
            Ok(())
        })
        .unwrap();
        let id = w.editor.pin().unwrap().commit();
        if different {
            act(&w.editor, |d| d.set(row, Item::RISK, 11)).unwrap();
        }
        let visible = w.editor.branches().review_revert(id).unwrap();
        assert_eq!(visible.field_conflicts().len(), usize::from(different));
        let refused = w.reader.branches().review_revert(id).err().unwrap();
        assert!(
            matches!(&refused,Error::Relational(e) if matches!(**e,worth_relational::Error::UnknownCommit(_)))
        );
        (
            format!("{:?}", refused.spec()),
            view.poll(),
            events.load(Ordering::SeqCst),
            format!("{:?}", view.stats()),
            rows(view.rows()),
        )
    };
    assert_eq!(twin(false), twin(true));
}
