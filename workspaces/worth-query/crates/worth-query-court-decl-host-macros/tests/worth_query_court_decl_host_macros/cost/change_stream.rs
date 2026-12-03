use serde_json::json;
use worth_dst::{DstRunner, Seed, Spec};

use crate::branch_merge_dx::{in_memory, schema::Edit};

#[test]
fn forward_pages_cover_the_exact_long_first_parent_suffix() {
    in_memory(|room| {
        let main = room.main();
        let side = room.cut(main, "unrelated");
        let session = room.session();
        let branches = session.branches();
        let first = branches
            .open_change_stream(main, None)
            .unwrap()
            .checkpoint();
        let mut block = first.clone();
        let mut starts = vec![first.clone()];
        let mut expected = Vec::new();
        for _ in 0..10 {
            room.edit(side, "nut", Edit::Receive(1));
            for _ in 0..250 {
                room.edit(main, "bolt", Edit::Receive(1));
            }
            let page = branches.open_change_stream(main, Some(&block)).unwrap();
            assert_eq!(page.commits().len(), 250);
            expected.extend(page.commits());
            block = page.checkpoint();
            starts.push(block.clone());
        }

        let mut actual = Vec::new();
        let mut pages = 0;
        let mut after = first;
        while actual.len() < expected.len() {
            let page = branches.open_change_stream(main, Some(&after)).unwrap();
            assert!(page.commits().len() > 0, "the cursor must advance");
            actual.extend(page.commits());
            assert_eq!(page.caught_up(), actual.len() == expected.len());
            pages += 1;
            after = page.checkpoint();
        }
        assert!(pages > 1, "catch-up uses multiple pages");
        assert_eq!(actual, expected);
        let end = branches.open_change_stream(main, Some(&after)).unwrap();
        assert_eq!(end.commits().len(), 0);

        let ranks: std::collections::BTreeMap<_, _> = expected
            .iter()
            .enumerate()
            .map(|(index, commit)| (*commit, index + 1))
            .collect();
        for seed in 0..256 {
            let trace = DstRunner::run(&Spec::new(Seed::new(seed), 0, 1), |_, runner| {
                let start = runner.rng().below(starts.len());
                let mut after = start * 250;
                let through = expected.len();
                let mut checkpoint = starts[start].clone();
                runner
                    .trace()
                    .push_json(
                        &json!({
                            "kind": "select", "after": after, "through": through,
                            "rows": [], "caught": false,
                        })
                        .to_string(),
                    )
                    .unwrap();
                loop {
                    let page = branches
                        .open_change_stream(main, Some(&checkpoint))
                        .unwrap();
                    let rows = page
                        .commits()
                        .map(|commit| ranks[&commit])
                        .collect::<Vec<_>>();
                    runner
                        .trace()
                        .push_json(
                            &json!({
                                "kind": "page", "after": after, "through": through,
                                "rows": rows, "caught": page.caught_up(),
                            })
                            .to_string(),
                        )
                        .unwrap();
                    let end = after + rows.len();
                    assert_eq!(rows, (after + 1..=end).collect::<Vec<_>>());
                    if page.caught_up() {
                        assert_eq!(end, through);
                        break;
                    }
                    assert!(end > after);
                    after = end;
                    checkpoint = page.checkpoint();
                }
                Ok::<_, std::io::Error>(())
            })
            .unwrap();
            write_trace(seed, trace.as_bytes());
        }
    });
}

fn write_trace(seed: u64, bytes: &[u8]) {
    let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let rows = std::str::from_utf8(bytes).unwrap();
    let states = [r#"{"kind":"init","after":0,"through":0,"rows":[],"caught":false}"#]
        .into_iter()
        .chain(rows.lines())
        .collect::<Vec<_>>()
        .join(",");
    std::fs::create_dir_all(&dir).unwrap();
    let itf = format!(
        r##"{{"#meta":{{"format":"ITF"}},"vars":["kind","after","through","rows","caught"],"states":[{states}]}}"##,
    );
    std::fs::write(dir.join(format!("forward_stream_{seed}.itf.json")), itf).unwrap();
}
