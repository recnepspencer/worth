//! A fork edited on both sides and merged back serves the closure of the
//! merged graph: the merge commit's edge changes drive the same maintenance
//! as any commit, so each branch answers from its own closure before the
//! merge and the target answers from the merged one after it.
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::branches::{BranchName, MergeOutcome, PreviewOutcome};
use worth_query_host::facade::eligibility::{
    WorthQueryAbilityEligibility as Verdict, WorthQueryEligibilityQuestion,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::program::{open_memory, principal, TransitiveHome};
use super::schema::*;

fn verdicts(
    home: &TransitiveHome,
    clock: &WorthQueryAdmissionClock,
    branch: Branch,
    docs: &[&str],
) -> Vec<Verdict> {
    let alice = home
        .session(principal(home, clock, "alice"))
        .on_branch(branch);
    let (verdicts, ledger) = alice.with_work_ledger().record(|alice| {
        docs.iter()
            .map(|doc| {
                alice
                    .eligibility(&WorthQueryEligibilityQuestion::new(
                        Desktop,
                        ReadViaFolder::reference(),
                        DocumentRow::COL.doc_id,
                        (*doc).to_owned(),
                    ))
                    .unwrap()
            })
            .collect::<Vec<_>>()
    });
    // Every answer on either branch comes from that branch's closure.
    assert!(
        ledger.authorization_index_entries_read() > 0,
        "the folder recursion reads the closure"
    );
    verdicts
}

fn edit(home: &TransitiveHome, clock: &WorthQueryAdmissionClock, branch: Branch, edit: GraphEdit) {
    home.session(principal(home, clock, "admin"))
        .on_branch(branch)
        .run(EditGraph {
            admin_folder: "F_ADMIN".to_owned(),
            edit,
        })
        .unwrap_or_else(|denial| panic!("the edit commits: {denial:?}"));
}

#[test]
fn a_fork_edited_on_both_sides_merges_into_the_closure_of_the_merged_graph() {
    use Verdict::{Denied, Eligible};
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let admin = home.session(principal(&home, &clock, "admin"));
    let main = admin.branch();
    let head = admin.branches().observe(main).expect("observe main");
    let alt = admin
        .branches()
        .create_branch(main, &BranchName::new("alt").unwrap(), head.revision())
        .expect("create alt")
        .branch();
    let docs = ["D2", "D3", "D4"];
    // Main gains a shortcut F0 -> F3; alt loses F2 -> F3.
    edit(
        &home,
        &clock,
        main,
        GraphEdit::LinkSubfolder {
            from: "F0".into(),
            to: "F3".into(),
        },
    );
    edit(
        &home,
        &clock,
        alt,
        GraphEdit::UnlinkSubfolder {
            from: "F2".into(),
            to: "F3".into(),
        },
    );
    // ReadViaFolder recurses three hops: F0 reaches F4 only through the shortcut.
    assert_eq!(
        verdicts(&home, &clock, main, &docs),
        [Eligible, Eligible, Eligible]
    );
    assert_eq!(
        verdicts(&home, &clock, alt, &docs),
        [Eligible, Denied, Denied]
    );

    let merged = match admin.branches().preview_merge(main, alt).expect("preview") {
        PreviewOutcome::Preview(preview) => admin
            .branches()
            .merge(main, alt, preview.review().expect("a whole preview"))
            .expect("the merge decides"),
        PreviewOutcome::AlreadyCurrent => panic!("alt has a change"),
    };
    assert!(matches!(merged, MergeOutcome::Merged { .. }), "{merged:?}");
    // Merged graph: F0 -> F1 -> F2, F0 -> F3 -> F4, F2 -> F1; no F2 -> F3.
    assert_eq!(
        verdicts(&home, &clock, main, &docs),
        [Eligible, Eligible, Eligible]
    );
    // Cutting the shortcut on the merged main leaves F3 unreachable: the
    // merge kept no stale path through the edge alt removed.
    edit(
        &home,
        &clock,
        main,
        GraphEdit::UnlinkSubfolder {
            from: "F0".into(),
            to: "F3".into(),
        },
    );
    assert_eq!(
        verdicts(&home, &clock, main, &docs),
        [Eligible, Denied, Denied]
    );
    // Alt is untouched by the merge into main.
    assert_eq!(
        verdicts(&home, &clock, alt, &docs),
        [Eligible, Denied, Denied]
    );
}
