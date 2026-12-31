use super::*;
use worth_query_ops::OpsLiveExt;

#[test]
fn hidden_link_and_sensitive_dispute_have_identical_release_and_wakes() {
    let twin = |different: bool| {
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
        act(
            &w.editor,
            SetRiskAndLink {
                row,
                risk: 9,
                link_to: different.then_some(w.hidden[2]),
            },
        )
        .unwrap();
        let id = w.editor.pin().unwrap().commit();
        if different {
            act(
                &w.editor,
                SetRiskAndLink {
                    row,
                    risk: 11,
                    link_to: None,
                },
            )
            .unwrap();
        }
        let visible = w
            .editor
            .branches()
            .review(worth_query_host::ReviewTarget::Revert(id))
            .unwrap();
        assert_eq!(
            visible
                .conflicts()
                .iter()
                .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .count(),
            usize::from(different)
        );
        let refused = w
            .reader
            .branches()
            .review(worth_query_host::ReviewTarget::Revert(id))
            .err()
            .unwrap();
        assert!(matches!(&refused, __e if __e.code() == "REL_UNKNOWN_COMMIT"));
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
