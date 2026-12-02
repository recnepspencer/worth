//! A warmed spatial index and its live watch must select the navigated root.
use super::*;

#[test]
fn workspace_navigation_reselects_spatial_rows_and_delivers_live_changes() {
    let directory = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("undo-spatial-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    for path in [None, Some(directory.as_path())] {
        let clock = WorthQueryAdmissionClock::system();
        let state = Arc::new(ProviderState::default());
        let home = program::open_on(path, vec![], &state, &clock);
        let session = home.local_session(local_owner(), &clock).unwrap();
        let probe = FindBounds {
            model: MODEL.into(),
            region: WorthQueryBox3DF64::from_f64([0.0; 3], [2.0; 3]),
        };
        session.run(add(1, [0.5; 3], [1.0; 3], None)).unwrap();
        session.ensure_index_ready(probe.clone()).unwrap();
        let mut live = session.live().watch(probe.clone()).unwrap();
        assert_eq!(ids(live.current().unwrap()), [1]);

        session.run(add(2, [1.0; 3], [2.0; 3], None)).unwrap();
        assert_eq!(ids(&live.refresh(&session).unwrap().unwrap()), [1, 2]);

        let steps = session.undo();
        let back = steps.undo(steps.cursor().unwrap().head).unwrap();
        assert_eq!(ids(&session.query(probe.clone()).unwrap()), [1]);
        assert_eq!(ids(&live.refresh(&session).unwrap().unwrap()), [1]);
        assert!(live.refresh(&session).unwrap().is_none());

        steps.redo(back.current_head).unwrap();
        assert_eq!(ids(&session.query(probe.clone()).unwrap()), [1, 2]);
        assert_eq!(ids(&live.refresh(&session).unwrap().unwrap()), [1, 2]);
        steps.undo(steps.cursor().unwrap().head).unwrap();
        let fold = |min, max| {
            worth_query_host::facade::ordered_index::WorthQuerySpatialBox3D::enclosing((
                [min; 3].map(CanonicalF64::from_f64),
                [max; 3].map(CanonicalF64::from_f64),
            ))
        };
        let _observe = super::survey::fold_range_at_commit(1, 3);
        session.run(add(3, [0.0; 3], [0.75; 3], None)).unwrap();
        let (committed, proposed) = super::survey::take_commit().expect("commit invariant folded");
        assert_eq!(committed, (fold(0.5, 1.0), fold(0.5, 1.0)));
        assert_eq!(proposed, (fold(0.0, 1.0), fold(0.0, 1.0)));
        assert_eq!(ids(&session.query(probe).unwrap()), [1, 3]);
        assert_eq!(ids(&live.refresh(&session).unwrap().unwrap()), [1, 3]);
        assert!(!steps.cursor().unwrap().can_redo);
        live.close().unwrap();
    }
}
