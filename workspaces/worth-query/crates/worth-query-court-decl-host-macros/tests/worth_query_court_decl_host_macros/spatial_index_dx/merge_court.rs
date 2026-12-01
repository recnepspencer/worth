//! Compare a warm stock 3D box index after merge with a fresh authored scan.
use super::*;
use worth_query_host::facade::branches::{BranchName, MergeOutcome, PreviewOutcome};

fn query() -> FindBounds {
    FindBounds {
        model: MODEL.into(),
        region: WorthQueryBox3DF64::from_f64([0.0; 3], [2.0; 3]),
    }
}

#[test]
fn a_two_parent_merge_maintains_a_warmed_spatial_box_index() {
    let directory = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("spatial-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    for path in [None, Some(directory.as_path())] {
        let clock = WorthQueryAdmissionClock::system();
        let state = Arc::new(ProviderState::default());
        let edges = (1..=32)
            .map(|id| {
                let start = 10.0 + id as f64;
                (id, [start; 3], [start + 1.0; 3])
            })
            .collect();
        let home = program::open_on(path, edges, &state, &clock);
        let session = home.local_session(local_owner(), &clock).unwrap();
        session.run(add(34, [2.0; 3], [3.0; 3], Some(1.0))).unwrap();
        let main = session.branch();
        let branches = session.branches();
        let name = BranchName::new("spatial-source").unwrap();
        let side = branches
            .create_branch(main, &name, branches.observe(main).unwrap().revision())
            .unwrap()
            .branch();
        let editor = home
            .local_session(local_owner(), &clock)
            .unwrap()
            .on_branch(side);
        editor.run(add(33, [0.5; 3], [1.0; 3], None)).unwrap();
        editor
            .run(CurveEdge {
                id: 34,
                radius: None,
            })
            .unwrap();
        session.run(add(35, [30.0; 3], [31.0; 3], None)).unwrap();
        session.ensure_index_ready(query()).unwrap();
        let mut watch = session.live().watch(query()).unwrap();
        assert_eq!(ids(watch.current().unwrap()), [34]);
        let radius_before = watch.current().unwrap()[0].radius;
        assert_eq!(radius_before.map(|r| r.as_f64()), Some(1.0));
        let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap() else {
            panic!("the source insertion and optional-field clear must join the target");
        };
        assert!(matches!(
            branches
                .merge(main, side, preview.review().unwrap())
                .unwrap(),
            MergeOutcome::Merged { .. }
        ));

        let fresh: Vec<_> = session
            .query(ReadEdges {
                model: MODEL.into(),
            })
            .unwrap()
            .into_iter()
            .filter(|row| {
                [row.min_x, row.min_y, row.min_z]
                    .into_iter()
                    .all(|lo| lo.as_f64() <= 2.0)
                    && [row.max_x, row.max_y, row.max_z]
                        .into_iter()
                        .all(|hi| hi.as_f64() >= 0.0)
            })
            .collect();
        assert_eq!(ids(&fresh), [33, 34]);
        assert!(
            fresh[1].radius.is_none(),
            "the merge must clear the optional radius"
        );
        assert_eq!(session.query(query()).unwrap(), fresh);
        let delivered = watch.refresh(&session).unwrap().unwrap();
        assert_eq!(delivered, fresh);
        record_clear(
            path.is_some(),
            radius_before,
            fresh[1].radius,
            delivered[1].radius,
        );
        assert!(watch.refresh(&session).unwrap().is_none());
        watch.close().unwrap();
        branches.delete_branch(&name).unwrap();
    }
}

fn record_clear(
    directory: bool,
    before: Option<CanonicalF64>,
    after: Option<CanonicalF64>,
    delivered: Option<CanonicalF64>,
) {
    let Some(root) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") else {
        return;
    };
    let path = std::path::PathBuf::from(root);
    std::fs::create_dir_all(&path).unwrap();
    let medium = if directory { "directory" } else { "memory" };
    let value = |radius: Option<CanonicalF64>| {
        radius.map_or_else(|| "null".to_owned(), |r| r.as_f64().to_string())
    };
    std::fs::write(
        path.join(format!("merge_optional_clear_{medium}.ndjson")),
        format!(
            "{{\"before\": {}, \"after\": {}, \"delivered\": {}}}\n",
            value(before),
            value(after),
            value(delivered)
        ),
    )
    .unwrap();
}
