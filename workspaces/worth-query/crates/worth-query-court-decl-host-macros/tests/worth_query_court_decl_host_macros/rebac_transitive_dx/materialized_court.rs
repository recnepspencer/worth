//! A fully materialized ability (#777 layer 2c) answers exactly as the same
//! path walked step by step: every point check and every listing, before and
//! after the graph moves, read from the materialization; diagnostics name it.
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::eligibility::{
    WorthQueryAbilityEligibility as Verdict, WorthQueryEligibilityQuestion,
    WorthQueryScopeEligibilityQuestion,
};

use super::program::{open_memory, principal, TransitiveHome};
use super::schema::*;

const USERS: [&str; 3] = ["alice", "bob", "outsider"];
const DOCS: [&str; 6] = ["D0", "D1", "D2", "D3", "D4", "D_SELF"];

/// Each user's verdict on each document, materialized and step by step,
/// with the materialization entries and fallbacks the materialized checks
/// recorded.
fn verdicts(
    home: &TransitiveHome,
    clock: &WorthQueryAdmissionClock,
) -> (Vec<Verdict>, Vec<Verdict>, u64, u64) {
    let (mut materialized, mut twin, mut read, mut fell_back) = (Vec::new(), Vec::new(), 0, 0);
    for user in USERS {
        let session = home.session(principal(home, clock, user));
        for doc in DOCS {
            let (verdict, ledger) = session.with_work_ledger().record(|session| {
                session
                    .eligibility(&WorthQueryEligibilityQuestion::new(
                        Desktop,
                        ReadMaterialized::reference(),
                        DocumentRow::COL.doc_id,
                        doc.to_owned(),
                    ))
                    .unwrap()
            });
            read += ledger.authorization_index_entries_read();
            fell_back += ledger.authorization_index_fallbacks();
            materialized.push(verdict);
            twin.push(
                session
                    .eligibility(&WorthQueryEligibilityQuestion::new(
                        Desktop,
                        ReadTwin::reference(),
                        DocumentRow::COL.doc_id,
                        doc.to_owned(),
                    ))
                    .unwrap(),
            );
        }
    }
    (materialized, twin, read, fell_back)
}

/// Each user's listing, materialized and step by step.
fn listings(
    home: &TransitiveHome,
    clock: &WorthQueryAdmissionClock,
) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
    let width = std::num::NonZeroUsize::new(16).unwrap();
    let mut both = (Vec::new(), Vec::new());
    for user in USERS {
        let session = home.session(principal(home, clock, user));
        let page = |materialized: bool| -> Vec<String> {
            let scopes = if materialized {
                session
                    .accessible_scopes(
                        &WorthQueryScopeEligibilityQuestion::new(
                            Desktop,
                            ReadMaterialized::reference(),
                            DocumentRow::COL.doc_id,
                        ),
                        width,
                        None,
                    )
                    .unwrap()
                    .scopes()
                    .to_vec()
            } else {
                session
                    .accessible_scopes(
                        &WorthQueryScopeEligibilityQuestion::new(
                            Desktop,
                            ReadTwin::reference(),
                            DocumentRow::COL.doc_id,
                        ),
                        width,
                        None,
                    )
                    .unwrap()
                    .scopes()
                    .to_vec()
            };
            scopes
                .into_iter()
                .map(|scope| format!("{scope:?}"))
                .collect()
        };
        both.0.push(page(true));
        both.1.push(page(false));
    }
    both
}

#[test]
fn a_materialized_ability_answers_as_its_steps_before_and_after_the_graph_moves() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let (materialized, twin, read, fell_back) = verdicts(&home, &clock);
    assert_eq!(materialized, twin);
    assert!(materialized.contains(&Verdict::Eligible) && materialized.contains(&Verdict::Denied));
    assert!(read > 0, "the checks read the materialization");
    assert_eq!(fell_back, 0);
    let (pages, twin_pages) = listings(&home, &clock);
    assert_eq!(pages, twin_pages);
    // Cutting F2 -> F3 moves the answers of both abilities alike.
    home.session(principal(&home, &clock, "admin"))
        .run(EditGraph {
            admin_folder: "F_ADMIN".to_owned(),
            edit: GraphEdit::UnlinkSubfolder {
                from: "F2".to_owned(),
                to: "F3".to_owned(),
            },
        })
        .expect("the unlink commits");
    let (after, twin_after, read, _) = verdicts(&home, &clock);
    assert_eq!(after, twin_after);
    assert_ne!(after, materialized, "the cut moved some answer");
    assert!(read > 0);
    let (pages, twin_pages) = listings(&home, &clock);
    assert_eq!(pages, twin_pages);
    // A materialized denial reads one stored pair and no edge.
    let alice = home.session(principal(&home, &clock, "alice"));
    let (denied, ledger) = alice.with_work_ledger().record(|session| {
        session
            .eligibility(&WorthQueryEligibilityQuestion::new(
                Desktop,
                ReadMaterialized::reference(),
                DocumentRow::COL.doc_id,
                "D4".to_owned(),
            ))
            .unwrap()
    });
    assert_eq!(denied, Verdict::Denied, "F2 -> F3 is cut");
    assert_eq!(
        (ledger.authorization_index_entries_read(), ledger.authorization_edges_inspected()),
        (1, 0),
        "one pair probe, no walk"
    );
}

#[test]
fn diagnostics_name_the_materialization_and_its_state() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let catalog = home.diagnostics().schema_catalog();
    let policy = catalog
        .authorization
        .ability_policies
        .iter()
        .find(|policy| policy.ability == "ReadMaterialized")
        .expect("installed");
    assert_eq!(policy.materialization.as_deref(), Some("read_materialized"));
    let states = home
        .diagnostics()
        .reachability_closures()
        .expect("inspectable");
    let state = states
        .iter()
        .find(|state| state.materialized)
        .expect("the materialization is listed");
    assert_eq!(
        (state.relation.as_str(), state.index.as_str()),
        ("ReadMaterialized", "read_materialized")
    );
    assert!(state.pairs > 0 && state.over_budget.is_none());
}
