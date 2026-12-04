//! Seeded grant and revocation scenarios exercised through the installed Host.
use std::num::NonZeroUsize;

use serde::Serialize;
use worth_dst::{DstRunner, Seed, Spec};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::eligibility::WorthQueryScopeEligibilityQuestion;

use super::program::{open_memory, principal, TransitiveHome};
use super::schema::*;

const DOCUMENTS: [&str; 6] = ["D0", "D1", "D2", "D3", "D4", "D_SELF"];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    cut: bool,
    requirement_added: bool,
    cursor: i32,
    width: usize,
    page: Vec<i32>,
    has_more: bool,
    next_cursor: i32,
    total: usize,
    shallow_stopped: bool,
}

fn observe(
    home: &TransitiveHome,
    clock: &WorthQueryAdmissionClock,
    cut: bool,
    requirement_added: bool,
    cursor: i32,
    width: usize,
) -> Row {
    let alice = home.session(principal(home, clock, "alice"));
    let question = WorthQueryScopeEligibilityQuestion::new(
        Desktop,
        ReadUnlessBlocked::reference(),
        DocumentFacts::doc_id(),
    );
    let after = DOCUMENTS
        .get(cursor as usize)
        .map(|name| (*name).to_owned());
    let page = alice
        .accessible_scopes(&question, NonZeroUsize::new(width).unwrap(), after.as_ref())
        .unwrap();
    let key = |name: &String| DOCUMENTS.iter().position(|doc| doc == name).unwrap() as i32;
    let listed = page.scopes().iter().map(key).collect::<Vec<_>>();
    let all = match (cut, requirement_added) {
        (false, false) => vec![0, 3, 4, 5],
        (false, true) => vec![0, 1, 3, 4, 5],
        (true, false) => vec![0, 2, 5],
        (true, true) => vec![0, 1, 2, 5],
    };
    let after_keys = all
        .iter()
        .copied()
        .filter(|&key| key > cursor)
        .collect::<Vec<_>>();
    let has_more = after_keys.len() > width;
    assert_eq!(listed, &after_keys[..after_keys.len().min(width)]);
    assert_eq!(page.total_reachable(), all.len());
    assert_eq!(page.has_more(), has_more);
    let next_cursor = page.next_cursor().map_or(-1, key);
    assert_eq!(next_cursor, if has_more { listed[width - 1] } else { -1 });

    let shallow = WorthQueryScopeEligibilityQuestion::new(
        Desktop,
        ReadUnlessUncertain::reference(),
        DocumentFacts::doc_id(),
    );
    let shallow_stopped = alice
        .accessible_scopes(&shallow, NonZeroUsize::MIN, None)
        .is_err();
    assert_eq!(shallow_stopped, !cut);
    Row {
        cut,
        requirement_added,
        cursor,
        width,
        page: listed,
        has_more: page.has_more(),
        next_cursor,
        total: page.total_reachable(),
        shallow_stopped,
    }
}

#[test]
fn seeded_revocations_and_prohibitions_preserve_keyset_pages() {
    let clock = WorthQueryAdmissionClock::system();
    let homes = [(false, false), (false, true), (true, false), (true, true)].map(|(cut, added)| {
        let home = open_memory(&clock);
        let admin = home.session(principal(&home, &clock, "admin"));
        if cut {
            admin
                .run(EditGraph {
                    admin_folder: "F_ADMIN".to_owned(),
                    edit: GraphEdit::UnlinkSubfolder {
                        from: "F1".to_owned(),
                        to: "F2".to_owned(),
                    },
                })
                .expect("revoke the subfolder edge");
        }
        if added {
            admin
                .run(EditGraph {
                    admin_folder: "F_ADMIN".to_owned(),
                    edit: GraphEdit::AddRequirement {
                        clearance: "C3".to_owned(),
                        doc: "D1".to_owned(),
                    },
                })
                .expect("add the unsatisfied universal predecessor");
        }
        (home, cut, added)
    });
    let directory = std::env::var_os("WORTH_DST_TRACE_DIR").map(std::path::PathBuf::from);
    if let Some(directory) = &directory {
        std::fs::create_dir_all(directory).unwrap();
    }
    for seed in 0..256 {
        DstRunner::run(&Spec::new(Seed::new(seed), 0, 1), |_, runner| {
            let (home, cut, added) = &homes[runner.rng().pick(&[0, 1, 2, 3])];
            let cursor = runner.rng().pick(&[-1, 0, 1, 2, 3, 4, 5]);
            let width = runner.rng().pick(&[1, 2, 3, 4]);
            let row = observe(home, &clock, *cut, *added, cursor, width);
            if let Some(directory) = &directory {
                let trace =
                    serde_json::json!({ "#meta": { "format": "ITF" }, "states": [{}, row] });
                std::fs::write(
                    directory.join(format!("rebac_{seed}.itf.json")),
                    serde_json::to_vec(&trace).unwrap(),
                )?;
            }
            Ok::<_, std::io::Error>(())
        })
        .unwrap();
    }
}
