//! Branch-local disclosure must govern both ranked hits and corpus measurements.
use super::{
    home_lease, keys, open_directory_home,
    ranked_titles::{FindRankedTitles, RankedTitles},
    ranked_visibility::SetTaskVisibility,
    schema::DaymarkSchema,
    Home, RenameTask,
};
use worth_execution::ExecutionRequest;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequest, branches::BranchName,
};
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

pub(super) mod persisted_ranking;
mod principal_scopes;

type Corpus<'a> = &'a [(u64, &'a str)];
type Request<'a, 'b, 'c> = WorthQueryApplicationRequest<'a, 'b, 'c, DaymarkSchema>;

#[test]
fn ranked_source_respects_row_membership_across_branch_navigation_and_reopen() {
    let location = std::env::temp_dir().join(format!("worth-ranked-source-{}", std::process::id()));
    std::fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let lease = home_lease();
    let execution = ExecutionRequest::leased(&lease);
    let long_match = format!("term term {}", "filler ".repeat(18));
    let nonmatch = "irrelevant ".repeat(300);
    let full = [
        (1, "term"),
        (2, long_match.as_str()),
        (3, nonmatch.as_str()),
    ];
    let restricted = &full[..2];
    let seed = full.map(|(key, text)| (key, text, 10, 20));
    let side_name = BranchName::new("ranked-side").unwrap();
    assert_ne!(authorized_winner(&full), authorized_winner(restricted));

    let home = open_directory_home(&directory.0, &execution, true, &seed);
    navigate_disclosure(&home, &side_name, &full, restricted);
    home.checkpoint(&execution).unwrap();
    home.close(&execution).unwrap().reclaim();

    let reopened = open_directory_home(&directory.0, &execution, false, &[]);
    check_reopened_disclosure(&reopened, &side_name, &full, restricted);
    reopened.close(&execution).unwrap().reclaim();
}

fn rebuild_ranking(request: &Request<'_, '_, '_>) {
    let index = request
        .query(ranked("term"))
        .open_index::<RankedTitles>()
        .unwrap();
    request.query(ranked("term")).rebuild_index(&index).unwrap();
}

fn ranked(term: &str) -> FindRankedTitles {
    FindRankedTitles {
        workspace: "main".into(),
        term: term.into(),
    }
}

fn winners(request: &Request<'_, '_, '_>, term: &str) -> Vec<u64> {
    keys(request.query(ranked(term)).execute().unwrap().rows())
}

fn navigate_disclosure(
    home: &Home,
    side_name: &BranchName,
    full: Corpus<'_>,
    restricted: Corpus<'_>,
) {
    let scope = request_scope();
    let authenticate = || authenticate_operator(home.runtime().installed_schema(), &scope);
    let reader = home.session(authenticate());
    let main = reader.branch();
    let branches = reader.branches();
    let before = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, side_name, before)
        .unwrap()
        .branch();
    let fork = home.session(authenticate()).on_branch(side);
    let main_request = reader.request(&scope);
    let side_request = fork.request(&scope);
    for request in [&main_request, &side_request] {
        rebuild_ranking(request);
        assert_eq!(winners(request, "term"), authorized_winner(full));
    }

    fork.run_with_key(
        SetTaskVisibility {
            workspace: "main".into(),
            key: 3,
            disclosed: false,
        },
        &17,
    )
    .unwrap();
    assert_eq!(winners(&main_request, "term"), authorized_winner(full));
    assert_eq!(
        winners(&side_request, "term"),
        authorized_winner(restricted)
    );
    let steps = fork.undo();
    let undone = steps.undo(steps.cursor().unwrap().head).unwrap();
    assert_eq!(winners(&side_request, "term"), authorized_winner(full));
    steps.redo(undone.current_head).unwrap();
    assert_eq!(
        winners(&side_request, "term"),
        authorized_winner(restricted)
    );
}

fn check_reopened_disclosure(
    home: &Home,
    side_name: &BranchName,
    full: Corpus<'_>,
    restricted: Corpus<'_>,
) {
    let scope = request_scope();
    let authenticate = || authenticate_operator(home.runtime().installed_schema(), &scope);
    let reader = home.session(authenticate());
    let side = reader
        .branches()
        .branch(side_name)
        .unwrap()
        .unwrap()
        .branch();
    let fork = home.session(authenticate()).on_branch(side);
    let main_request = reader.request(&scope);
    let side_request = fork.request(&scope);
    for (request, corpus) in [(&main_request, full), (&side_request, restricted)] {
        assert_eq!(winners(request, "term"), authorized_winner(corpus));
    }

    let disclose = |disclosed, idempotency| {
        fork.run_with_key(
            SetTaskVisibility {
                workspace: "main".into(),
                key: 3,
                disclosed,
            },
            &idempotency,
        )
        .unwrap();
    };
    disclose(true, 18);
    assert_eq!(winners(&side_request, "term"), authorized_winner(full));
    let winning_title = "term term term private";
    fork.run_with_key(
        RenameTask {
            key: 3,
            title: winning_title.into(),
        },
        &19,
    )
    .unwrap();
    let renewed = [full[0], full[1], (3, winning_title)];
    assert_eq!(authorized_winner(&renewed), [3]);
    assert_eq!(winners(&side_request, "term"), authorized_winner(&renewed));
    assert_eq!(winners(&side_request, "private"), [3]);
    disclose(false, 20);
    assert!(winners(&side_request, "private").is_empty());
    assert_eq!(
        winners(&side_request, "term"),
        authorized_winner(restricted)
    );
}

fn authorized_winner(rows: &[(u64, &str)]) -> Vec<u64> {
    use std::cmp::Reverse;

    let documents: Vec<_> = rows
        .iter()
        .map(|&(key, text)| {
            let length = text.split_ascii_whitespace().count() as u64;
            let frequency = text
                .split_ascii_whitespace()
                .filter(|word| *word == "term")
                .count() as u64;
            (key, length, frequency)
        })
        .collect();
    let avg = (documents.iter().map(|(_, length, _)| length).sum::<u64>() / documents.len() as u64)
        .max(1);
    let df = documents.iter().filter(|(_, _, tf)| *tf > 0).count() as u64;
    let idf = ((2 * documents.len() as u64 + 1) * 100) / (2 * df + 1);
    documents
        .into_iter()
        .filter(|(_, _, tf)| *tf > 0)
        .max_by_key(|(key, length, tf)| {
            let normalized = 8_800 * avg * tf / (40 * avg * tf + 12 * avg + 36 * length);
            (normalized * idf / 100, Reverse(*key))
        })
        .map(|(key, _, _)| key)
        .into_iter()
        .collect()
}

pub(super) struct RankedSourceDirectory(pub(super) std::path::PathBuf);

impl Drop for RankedSourceDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
