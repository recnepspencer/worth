//! Folder recursion answered by the maintained closure the schema declares on
//! `Subfolder` (#777 layer 2): checks read closure entries, every edge write
//! moves the closure in its own commit, and a link that would exceed the
//! declared depth is refused with the closure left as it was.
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::eligibility::{
    WorthQueryAbilityEligibility as Verdict, WorthQueryEligibilityQuestion,
};

use super::program::{open_memory, principal, TransitiveHome};
use super::schema::*;

fn read_via_folder(
    doc: &str,
) -> WorthQueryEligibilityQuestion<TransitiveSchema, Desktop, ReadViaFolder, DocId> {
    WorthQueryEligibilityQuestion::new(
        Desktop,
        ReadViaFolder::reference(),
        DocumentFacts::doc_id(),
        doc.to_owned(),
    )
}

/// Alice's verdicts on D3 (three folders deep) and D4 (four deep, past the
/// step's depth of three), with the closure entries the checks read.
fn alice_on_deep_documents(
    home: &TransitiveHome,
    clock: &WorthQueryAdmissionClock,
) -> (Verdict, Verdict, u64) {
    let alice = home.session(principal(home, clock, "alice"));
    let ((d3, d4), ledger) = alice.with_work_ledger().record(|session| {
        (
            session.eligibility(&read_via_folder("D3")).unwrap(),
            session.eligibility(&read_via_folder("D4")).unwrap(),
        )
    });
    (d3, d4, ledger.authorization_index_entries_read())
}

fn edit(
    home: &TransitiveHome,
    clock: &WorthQueryAdmissionClock,
    edit: GraphEdit,
) -> Result<(), String> {
    home.session(principal(home, clock, "admin"))
        .run(EditGraph {
            admin_folder: "F_ADMIN".to_owned(),
            edit,
        })
        .map(|_| ())
        .map_err(|denial| format!("{denial:?}"))
}

#[test]
fn folder_recursion_reads_the_closure_and_keeps_the_steps_depth() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let (d3, d4, entries) = alice_on_deep_documents(&home, &clock);
    assert_eq!(d3, Verdict::Eligible, "F0 -> F3 is three hops");
    assert_eq!(
        d4,
        Verdict::Denied,
        "F0 -> F4 is four hops, past the step's three"
    );
    assert!(
        entries > 0,
        "the subfolder step read the maintained closure"
    );
}

#[test]
fn a_shortcut_link_and_its_removal_move_the_closure_in_their_own_commits() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let link = |from: &str, to: &str| GraphEdit::LinkSubfolder {
        from: from.to_owned(),
        to: to.to_owned(),
    };
    edit(&home, &clock, link("F0", "F3")).expect("a shortcut shortens every path");
    let (_, d4, _) = alice_on_deep_documents(&home, &clock);
    assert_eq!(d4, Verdict::Eligible, "F0 -> F3 -> F4 is two hops");
    edit(
        &home,
        &clock,
        GraphEdit::UnlinkSubfolder {
            from: "F0".to_owned(),
            to: "F3".to_owned(),
        },
    )
    .expect("the shortcut unlinks");
    let (d3, d4, _) = alice_on_deep_documents(&home, &clock);
    assert_eq!((d3, d4), (Verdict::Eligible, Verdict::Denied));
}

#[test]
fn a_link_past_the_declared_depth_is_refused_and_leaves_the_closure_unchanged() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let before = alice_on_deep_documents(&home, &clock);
    // F0 -> F4 is already the declared four hops; F4 -> F_ADMIN makes five.
    let refused = edit(
        &home,
        &clock,
        GraphEdit::LinkSubfolder {
            from: "F4".to_owned(),
            to: "F_ADMIN".to_owned(),
        },
    )
    .expect_err("the closure ceiling refuses the link");
    assert!(
        refused.contains("ReachabilityCapacityExceeded"),
        "the refusal names the closure ceiling: {refused}"
    );
    let after = alice_on_deep_documents(&home, &clock);
    assert_eq!((after.0, after.1), (before.0, before.1));
}

/// The compiled plan an operator inspects is the plan that runs: the folder
/// recursion reads the declared closure and the single hops stay live; the
/// relation shows its declared closure ceiling.
#[test]
fn diagnostics_show_the_compiled_plan_and_the_closure_ceiling() {
    use worth_query_host::facade::diagnostics::GraphLawSummary;
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let catalog = home.diagnostics().schema_catalog();
    let read_via_folder = catalog
        .authorization
        .ability_policies
        .iter()
        .find(|policy| policy.ability == "ReadViaFolder")
        .expect("ReadViaFolder is installed");
    // The rule's `ne_actor` condition expands it into more than one path;
    // every one recurses through the closure.
    assert!(!read_via_folder.step_plans.is_empty());
    for steps in &read_via_folder.step_plans {
        assert_eq!(
            steps,
            &["live:probe", "closure:subfolder_closure", "live:probe"]
        );
    }
    let subfolder = catalog
        .relations
        .iter()
        .find(|relation| relation.name == "Subfolder")
        .expect("Subfolder is installed");
    assert!(subfolder
        .graph_laws
        .contains(&GraphLawSummary::ReachabilityClosure {
            index: "subfolder_closure".to_owned(),
            max_depth: 4,
            max_pairs: 4_096,
        }));
}
