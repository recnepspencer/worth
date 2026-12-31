use super::*;

#[test]
fn display_validates_twenty_unchanged_answers_without_evaluating_them() {
    use super::super::fixture::{editor_home, Cad, Count, Edit as PartEdit, Part, PartCount};
    use super::super::live_frames::{install, offered};
    use worth_query_host::{DisplayFrame, Shown};
    for edits in [1, 100] {
        let (home, s) = editor_home();
        let a = super::super::live_queries::insert(&s, "a", 3);
        let b = super::super::live_queries::insert(&s, "b", 0);
        let mut d = s.live_display().unwrap();
        install(&mut d);
        let demand = |v: &Shown<Cad>| {
            for tag in 0..20 {
                let x = v.pin().once::<PartCount>(Count::X(a).tagged(tag));
                assert_eq!(x.unwrap(), 3);
            }
        };
        demand(d.shown().unwrap());
        assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
        for i in 1..=edits {
            s.act(
                worth_query_host::Run::fresh(s.principal(), PartEdit {}),
                |w, _| w.set(b, Part::X, i),
            )
            .and_then(worth_query_host::Acted::executed)
            .unwrap();
        }
        let next = offered(&mut d);
        let stats = || {
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .question_stats::<PartCount>(next.shown().pin(), None)
                .unwrap()
        };
        let start = stats();
        demand(next.shown());
        let diff = stats().since(start).unwrap();
        assert_eq!((diff.settlement.executions, diff.memo_hits), (0, 20));
    }
}

#[test]
fn a_display_resets_after_window_overflow_under_continuous_rights() {
    use super::super::live_frames::{install, offered};
    use worth_query_host::DisplayChange;
    let World { editor, viewer, .. } = configured(|c| {
        c.delivery(worth_query_open::DeliveryPolicy {
            live_capacity: std::num::NonZeroUsize::MIN,
            ..Default::default()
        })
    });
    let mut d = viewer.live_display().unwrap();
    install(&mut d);
    insert(&editor, "one", 1);
    insert(&editor, "two", 2);
    assert!(matches!(offered(&mut d).change(), DisplayChange::Reset));
    assert!(d.shown().is_some());
}
