use super::*;

#[test]
fn hidden_targets_only_change_declared_answers_and_public_wakes() {
    let home = builder(&RamDisk::new()).open().unwrap().0;
    let editor = home.session(principal(&home, "editor", OWNER)).unwrap();
    let reader = home.session(principal(&home, "customer", VIEWER)).unwrap();
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("supplier", editor.principal()),
        OWNER,
        GrantTarget::Scope(private),
    );
    let root = edit(&editor, |d| d.insert(item(7, 0)));
    let mut watch = reader.live_released::<Policy>(root).unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    watch
        .notifications()
        .on_dirty(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    let mut shipping = reader.live_fold::<Shipping>(root).unwrap();
    let p = reader.pin().unwrap();
    assert_eq!(
        run(&p, |w| watch.poll(w)),
        Frame::Reset(Some(Word::empty()))
    );
    assert_eq!(
        run(&p, |w| shipping.poll(w)),
        Frame::Reset(Reduced::Complete(Grams(7)))
    );
    for count in [1, 2] {
        let hidden = edit(&editor, |d| {
            let mut last = root;
            for _ in 0..count {
                last = d.in_scope(private).insert(item(91, 8))?;
                d.in_scope(ScopeKey::DEFAULT).relate_identified(
                    root,
                    last,
                    Line { quantity: 1 },
                )?;
            }
            Ok(last)
        });
        let pin = reader.pin().unwrap();
        assert_eq!(pin.released::<Policy>(hidden).unwrap(), None);
        assert_eq!(
            run(&pin, |w| pin.folded::<Mass>(w, root)),
            Reduced::Complete(Grams(7))
        );
        assert_eq!(
            run(&pin, |w| pin.folded::<Shipping>(w, root)),
            Reduced::Undisclosed
        );
        let expected = Word {
            own: 0,
            inherited: 8,
        };
        assert_eq!(pin.released::<Policy>(root).unwrap(), Some(expected));
        assert_eq!(
            run(&pin, |w| watch.poll(w)),
            if count == 1 {
                Frame::Delta(Some(expected))
            } else {
                Frame::Quiet
            }
        );
        assert_eq!(
            run(&pin, |w| shipping.poll(w)),
            if count == 1 {
                Frame::Delta(Reduced::Undisclosed)
            } else {
                Frame::Quiet
            }
        );
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
    }
}
