//! End-to-end Host court proving transitive cycles, depth ceilings, `ne_actor`,
//! non-vacuous `throughAll`, mid-chain `SubjectReachCache` invalidation,
//! historical snapshot reads after head cache population, and branch isolation.
use std::num::NonZeroUsize;

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::branches::BranchName;
use worth_query_host::facade::eligibility::{
    WorthQueryAbilityEligibility as Verdict, WorthQueryEligibilityQuestion,
    WorthQueryScopeEligibilityQuestion,
};

use super::program::{open_memory, principal};
use super::schema::*;

const ALL_DOCS: [&str; 6] = ["D0", "D1", "D2", "D3", "D4", "D_SELF"];

fn folder_q() -> WorthQueryScopeEligibilityQuestion<
    TransitiveSchema,
    Desktop,
    ReadViaFolder,
    <DocumentRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("doc_id") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(
        Desktop,
        ReadViaFolder::reference(),
        DocumentRow::COL.doc_id,
    )
}

fn strict_q() -> WorthQueryScopeEligibilityQuestion<
    TransitiveSchema,
    Desktop,
    ReadStrictSub,
    <DocumentRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("doc_id") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(
        Desktop,
        ReadStrictSub::reference(),
        DocumentRow::COL.doc_id,
    )
}

fn cleared_q() -> WorthQueryScopeEligibilityQuestion<
    TransitiveSchema,
    Desktop,
    ReadCleared,
    <DocumentRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("doc_id") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(
        Desktop,
        ReadCleared::reference(),
        DocumentRow::COL.doc_id,
    )
}

fn docs(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn transitive_cycles_depth_ceiling_and_ne_actor_match_across_all_host_apis() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let width = NonZeroUsize::new(16).unwrap();
    let candidates = docs(&ALL_DOCS);

    let alice = home.session(principal(&home, &clock, "alice"));
    let bob = home.session(principal(&home, &clock, "bob"));
    let outsider = home.session(principal(&home, &clock, "outsider"));

    // 1. Alice on ReadViaFolder (reflexive depth 3 + ne_actor):
    // F0->F1->F2->F3 reaches D0..D3; D4 is depth 4 (excluded); D_SELF is authored by alice (excluded).
    let alice_folder_page = alice.accessible_scopes(&folder_q(), width, None).unwrap();
    assert_eq!(alice_folder_page.scopes(), &docs(&["D0", "D1", "D2", "D3"]));
    let alice_folder_batch = alice.eligible_scopes(&folder_q(), &candidates).unwrap();
    assert!(alice_folder_batch.reused_cache());
    for doc in ALL_DOCS {
        let point = alice
            .eligibility(&WorthQueryEligibilityQuestion::new(
                Desktop,
                ReadViaFolder::reference(),
                DocumentRow::COL.doc_id,
                doc.to_owned(),
            ))
            .unwrap();
        assert_eq!(
            alice_folder_batch.verdict(&doc.to_owned()),
            Some(point),
            "batch vs point mismatch for alice on {doc}"
        );
    }

    // 2. Alice on ReadStrictSub (strict depth 3): excludes F0's D0 and D_SELF.
    let alice_strict = alice.accessible_scopes(&strict_q(), width, None).unwrap();
    assert_eq!(alice_strict.scopes(), &docs(&["D1", "D2", "D3"]));

    // 3. Bob starts at F2 inside cycle F2->F1->F2 (strict depth 3): reaches F1 (D1), F2 via cycle (D2), F3 (D3), F4 (D4)!
    let bob_strict = bob.accessible_scopes(&strict_q(), width, None).unwrap();
    assert_eq!(bob_strict.scopes(), &docs(&["D1", "D2", "D3", "D4"]));

    // 4. Outsider short-circuits empty on all policies.
    let out_page = outsider
        .accessible_scopes(&folder_q(), width, None)
        .unwrap();
    assert!(out_page.scopes().is_empty());
    assert!(out_page.short_circuited_empty());
}

#[test]
fn through_all_mid_chain_cache_invalidation_pin_after_head_and_branch_isolation() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let width = NonZeroUsize::new(16).unwrap();

    let alice = home.session(principal(&home, &clock, "alice"));
    let bob = home.session(principal(&home, &clock, "bob"));
    let admin = home.session(principal(&home, &clock, "admin"));

    // 1. Non-vacuous throughAll: D0 (0 reqs) Denied, D1 ({C1,C2}) Eligible for alice / Denied for bob, D2 ({C1,C3}) Denied.
    let alice_cl = alice.accessible_scopes(&cleared_q(), width, None).unwrap();
    assert_eq!(alice_cl.scopes(), &docs(&["D1"]));
    assert!(!alice_cl.reused_cache());
    let bob_cl = bob.accessible_scopes(&cleared_q(), width, None).unwrap();
    assert!(bob_cl.scopes().is_empty());
    assert!(bob_cl.short_circuited_empty());
    assert_eq!(
        alice
            .eligibility(&WorthQueryEligibilityQuestion::new(
                Desktop,
                ReadCleared::reference(),
                DocumentRow::COL.doc_id,
                "D0".to_owned(),
            ))
            .unwrap(),
        Verdict::Denied
    );

    // Populate alice's folder cache as well.
    let f_cold = alice.accessible_scopes(&folder_q(), width, None).unwrap();
    assert_eq!(f_cold.scopes(), &docs(&["D0", "D1", "D2", "D3"]));
    assert!(!f_cold.reused_cache());

    // 2. Unrelated mutation (editing D4's note) preserves BOTH caches!
    admin
        .run(EditGraph {
            admin_folder: "F_ADMIN".to_owned(),
            edit: GraphEdit::TouchNote {
                doc: "D4".to_owned(),
                note: 42,
            },
        })
        .expect("unrelated note edit commits");
    assert!(alice
        .accessible_scopes(&folder_q(), width, None)
        .unwrap()
        .reused_cache());
    assert!(alice
        .accessible_scopes(&cleared_q(), width, None)
        .unwrap()
        .reused_cache());

    // 3. Create a named branch `alt` and pin a snapshot on `main` BEFORE mutating `main`.
    let head = admin
        .branches()
        .observe(admin.branch())
        .expect("observe serving head");
    let alt_branch = admin
        .branches()
        .create_branch(
            admin.branch(),
            &BranchName::new("alt").unwrap(),
            head.revision(),
        )
        .expect("create branch alt");
    let pinned_main = alice.pin_snapshot().expect("pin main before mutations");

    // 4. Mid-chain transitive unlink F1 -> F2 on `main` MUST immediately invalidate alice's folder cache!
    admin
        .run(EditGraph {
            admin_folder: "F_ADMIN".to_owned(),
            edit: GraphEdit::UnlinkSubfolder {
                from: "F1".to_owned(),
                to: "F2".to_owned(),
            },
        })
        .expect("unlink F1->F2 commits");
    let after_unlink = alice.accessible_scopes(&folder_q(), width, None).unwrap();
    assert!(
        !after_unlink.reused_cache(),
        "mid-chain unlink must invalidate cache"
    );
    assert_eq!(after_unlink.scopes(), &docs(&["D0", "D1"]));

    // 5. Adding new unsatisfied requirement C3 -> D1 MUST immediately invalidate alice's throughAll cache!
    admin
        .run(EditGraph {
            admin_folder: "F_ADMIN".to_owned(),
            edit: GraphEdit::AddRequirement {
                clearance: "C3".to_owned(),
                doc: "D1".to_owned(),
            },
        })
        .expect("add C3->D1 requirement commits");
    let after_req = alice.accessible_scopes(&cleared_q(), width, None).unwrap();
    assert!(
        !after_req.reused_cache(),
        "new requirement edge must invalidate throughAll cache"
    );
    assert!(after_req.scopes().is_empty());
    assert!(after_req.short_circuited_empty());

    // 6. Query historical `pinned_main` AFTER head populated cache: no stale bleed and no head poisoning!
    let pin_folder = pinned_main
        .accessible_scopes(&folder_q(), width, None)
        .unwrap();
    assert_eq!(pin_folder.scopes(), &docs(&["D0", "D1", "D2", "D3"]));
    let pin_cleared = pinned_main
        .accessible_scopes(&cleared_q(), width, None)
        .unwrap();
    assert_eq!(pin_cleared.scopes(), &docs(&["D1"]));
    // Head must still report post-mutation results cleanly.
    assert_eq!(
        alice
            .accessible_scopes(&folder_q(), width, None)
            .unwrap()
            .scopes(),
        &docs(&["D0", "D1"])
    );
    assert!(alice
        .accessible_scopes(&cleared_q(), width, None)
        .unwrap()
        .scopes()
        .is_empty());

    // 7. Multi-branch isolation: `alt` still has untouched F1->F2 and {C1,C2} on D1!
    let alice_alt = alice.clone().on_branch(alt_branch.branch());
    assert_eq!(
        alice_alt
            .accessible_scopes(&folder_q(), width, None)
            .unwrap()
            .scopes(),
        &docs(&["D0", "D1", "D2", "D3"])
    );
    assert_eq!(
        alice_alt
            .accessible_scopes(&cleared_q(), width, None)
            .unwrap()
            .scopes(),
        &docs(&["D1"])
    );
    // Main remains unaffected by alt's cache entry.
    assert_eq!(
        alice
            .accessible_scopes(&folder_q(), width, None)
            .unwrap()
            .scopes(),
        &docs(&["D0", "D1"])
    );
}

#[test]
fn installed_transitive_and_universal_denies_override_all_grants() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let alice = home.session(principal(&home, &clock, "alice"));
    let question = WorthQueryScopeEligibilityQuestion::new(
        Desktop,
        ReadUnlessBlocked::reference(),
        DocumentRow::COL.doc_id,
    );
    let page = alice
        .accessible_scopes(&question, NonZeroUsize::new(10).unwrap(), None)
        .unwrap();
    assert_eq!(page.scopes(), &docs(&["D0", "D3", "D4", "D_SELF"]));
    let candidates = docs(&["D0", "D1", "D2"]);
    let batch = alice.eligible_scopes(&question, &candidates).unwrap();
    assert_eq!(
        batch.into_entries(),
        [
            (candidates[0].clone(), Verdict::Eligible),
            (candidates[1].clone(), Verdict::Denied),
            (candidates[2].clone(), Verdict::Denied)
        ]
    );
    for doc in ["D1", "D2"] {
        let point = WorthQueryEligibilityQuestion::new(
            Desktop,
            ReadUnlessBlocked::reference(),
            DocumentRow::COL.doc_id,
            doc.to_owned(),
        );
        assert_eq!(alice.eligibility(&point).unwrap(), Verdict::Denied);
    }

    let uncertain = WorthQueryScopeEligibilityQuestion::new(
        Desktop,
        ReadUnlessUncertain::reference(),
        DocumentRow::COL.doc_id,
    );
    assert!(alice
        .accessible_scopes(&uncertain, NonZeroUsize::new(10).unwrap(), None)
        .is_err());
    let point = WorthQueryEligibilityQuestion::new(
        Desktop,
        ReadUnlessUncertain::reference(),
        DocumentRow::COL.doc_id,
        "D2".to_owned(),
    );
    assert!(alice.eligibility(&point).is_err());
}
