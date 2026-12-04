//! End-to-end court for single-pass batch scope eligibility (`eligible_scopes`),
//! branch-pruned keyset-paginated list scoping (`accessible_scopes`), outsider
//! short-circuiting, incremental per-scope cache reuse & invalidation, pinned
//! snapshots, and keys that are not unique to one scope.
use std::num::NonZeroUsize;

use worth_query_host::facade::eligibility::{
    WorthQueryAbilityEligibility as Verdict, WorthQueryScopeEligibilityQuestion,
};

use super::program::{open, DOCUMENTS};
use super::*;

fn approve_scopes() -> WorthQueryScopeEligibilityQuestion<
    QmsSchema,
    Qms,
    Approve,
    <DocumentRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("document_id") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(Qms, Approve::reference(), DocumentRow::COL.document_id)
}

fn review_scopes() -> WorthQueryScopeEligibilityQuestion<
    QmsSchema,
    Qms,
    ReviewDocuments,
    <DocumentRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("document_id") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(
        Qms,
        ReviewDocuments::reference(),
        DocumentRow::COL.document_id,
    )
}

/// `Approve` asked by each document's non-unique `approved` flag.
fn approve_by_flag() -> WorthQueryScopeEligibilityQuestion<
    QmsSchema,
    Qms,
    Approve,
    <DocumentRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("approved") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(Qms, Approve::reference(), DocumentRow::COL.approved)
}

/// `ReviewDocuments` listed by each document's non-unique `approved` flag.
fn review_by_flag() -> WorthQueryScopeEligibilityQuestion<
    QmsSchema,
    Qms,
    ReviewDocuments,
    <DocumentRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("approved") },
    >>::Selector,
> {
    WorthQueryScopeEligibilityQuestion::new(
        Qms,
        ReviewDocuments::reference(),
        DocumentRow::COL.approved,
    )
}

/// The site admin approves each of `documents` (granting itself the role).
fn approve_as_admin(admin: &Session<'_>, documents: &[&str]) {
    for document in documents {
        assign(
            admin,
            &format!("admin-approves-{document}"),
            1,
            "approver",
            document,
        );
        assert!(approves(admin, document), "admin approves {document}");
    }
}

#[test]
fn eligible_scopes_matches_point_verdicts_caches_and_short_circuits_outsiders() {
    let path = temp_home_path("batch-check-many");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let (counter, _guard) = count_commits(&home);
    let candidates: Vec<String> = ["D1", "D2", "D3", "D999-missing"]
        .into_iter()
        .map(str::to_owned)
        .collect();

    // Alice approves D1 only; unknown D999 returns Denied (no existence oracle).
    let alice = session(&home, &clock, "alice");
    let first = alice
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("alice batch eligibility succeeds");
    assert!(!first.reused_cache(), "cold cache on first evaluation");
    assert!(!first.short_circuited_empty());
    assert_eq!(first.verdict(&"D1".to_owned()), Some(Verdict::Eligible));
    assert_eq!(first.verdict(&"D2".to_owned()), Some(Verdict::Denied));
    assert_eq!(first.verdict(&"D3".to_owned()), Some(Verdict::Denied));
    assert_eq!(
        first.verdict(&"D999-missing".to_owned()),
        Some(Verdict::Denied)
    );
    let eligible: Vec<&String> = first.eligible().collect();
    assert_eq!(eligible, vec![&"D1".to_owned()]);

    // Repeat call on same snapshot hits the per-scope reach cache.
    let second = alice
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("cached batch eligibility succeeds");
    assert!(
        second.reused_cache(),
        "same snapshot must reuse reach cache"
    );
    assert_eq!(second.into_entries(), first.into_entries());

    // Bob authors D1 (deny dominates allow) => D1 Denied.
    let bob = session(&home, &clock, "bob");
    let bob_batch = bob
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("bob batch eligibility succeeds");
    assert_eq!(bob_batch.verdict(&"D1".to_owned()), Some(Verdict::Denied));

    // Erin holds zero roles => dead-branch outsider short-circuit!
    let erin = session(&home, &clock, "erin");
    let erin_batch = erin
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("outsider batch succeeds");
    assert!(
        erin_batch.short_circuited_empty(),
        "outsider must short-circuit with empty allow reach"
    );
    assert!(erin_batch.iter().all(|(_, v)| v == Verdict::Denied));

    // Dave is disabled => every candidate reports Disabled without resolving scopes.
    let dave = session(&home, &clock, "dave");
    let dave_batch = dave
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("disabled principal batch succeeds");
    assert!(dave_batch.short_circuited_empty());
    assert!(dave_batch.iter().all(|(_, v)| v == Verdict::Disabled));

    // Unrelated commit (granting erin on D3) does NOT invalidate alice's reach cache!
    let admin = session(&home, &clock, "admin");
    assign(&admin, "erin-approves-d3", 6, "approver", "D3");
    let after_unrelated = alice
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("alice after unrelated commit");
    assert!(
        after_unrelated.reused_cache(),
        "unrelated commit outside alice's footprint must reuse alice's reach cache"
    );
    assert_eq!(
        after_unrelated.verdict(&"D1".to_owned()),
        Some(Verdict::Eligible)
    );

    // Revoking alice's own assignment immediately invalidates her cache!
    revoke(&admin, "alice-approves-d1");
    let after_revoke = alice
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("alice after own revocation");
    assert!(
        !after_revoke.reused_cache(),
        "revoking an edge in alice's footprint must invalidate her reach cache"
    );
    assert!(after_revoke.short_circuited_empty());
    assert_eq!(
        after_revoke.verdict(&"D1".to_owned()),
        Some(Verdict::Denied)
    );
    assert_eq!(commits(&counter), 2, "only the 2 admin mutations committed");
}

#[test]
fn accessible_scopes_paginates_by_keyset_prunes_outsiders_and_honors_snapshots() {
    let path = temp_home_path("lookup-resources");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let width = NonZeroUsize::new(2).unwrap();

    // Carol is a site reader => reaches all 5 published documents ["D1".."D5"].
    let carol = session(&home, &clock, "carol");
    let p1 = carol
        .accessible_scopes(&review_scopes(), width, None)
        .expect("page 1");
    assert_eq!(p1.scopes(), &["D1".to_owned(), "D2".to_owned()]);
    assert!(p1.has_more());
    assert_eq!(p1.total_reachable(), 5);
    assert_eq!(p1.next_cursor(), Some(&"D2".to_owned()));
    assert!(!p1.short_circuited_empty());

    let p2 = carol
        .accessible_scopes(&review_scopes(), width, p1.next_cursor())
        .expect("page 2");
    assert_eq!(p2.scopes(), &["D3".to_owned(), "D4".to_owned()]);
    assert!(p2.has_more());
    assert!(p2.reused_cache(), "page 2 reuses carol's reach cache");

    let p3 = carol
        .accessible_scopes(&review_scopes(), width, p2.next_cursor())
        .expect("page 3");
    assert_eq!(p3.scopes(), &["D5".to_owned()]);
    assert!(!p3.has_more());
    assert_eq!(p3.next_cursor(), None);
    assert!(p3.reused_cache(), "page 3 reuses carol's reach cache");

    let all: Vec<String> = [p1.into_scopes(), p2.into_scopes(), p3.into_scopes()]
        .into_iter()
        .flatten()
        .collect();
    let expected: Vec<String> = DOCUMENTS.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(all, expected);

    // Outsider erin gets an empty short-circuited page without table scans.
    let erin = session(&home, &clock, "erin");
    let erin_page = erin
        .accessible_scopes(&review_scopes(), width, None)
        .expect("outsider lookup");
    assert!(erin_page.scopes().is_empty());
    assert!(!erin_page.has_more());
    assert_eq!(erin_page.total_reachable(), 0);
    assert!(erin_page.short_circuited_empty());

    // Pinned snapshot keeps carol's 5 reachable scopes even after her reader role is revoked.
    let pinned = carol.pin_snapshot().expect("carol pins snapshot");
    revoke(&session(&home, &clock, "admin"), "carol-reads-site");
    let head_after = carol
        .accessible_scopes(&review_scopes(), width, None)
        .expect("carol head after revoke");
    assert!(head_after.scopes().is_empty());
    assert!(head_after.short_circuited_empty());

    let pinned_p1 = pinned
        .accessible_scopes(&review_scopes(), width, None)
        .expect("pinned page 1");
    assert_eq!(pinned_p1.scopes(), &["D1".to_owned(), "D2".to_owned()]);
    assert_eq!(pinned_p1.total_reachable(), 5);
}

/// A candidate key is matched only among the scopes the asker reaches, so
/// how many unreachable scopes share it cannot change the answer: one or two
/// approved documents alice cannot approve give byte-identical verdicts.
#[test]
fn shared_keys_answer_identically_however_many_unreachable_scopes_carry_them() {
    let answers = [&["D2"][..], &["D2", "D3"][..]].map(|approved| {
        let path = temp_home_path(&format!("shared-key-{}", approved.len()));
        let clock = WorthQueryAdmissionClock::system();
        let home = open(&path, &clock);
        approve_as_admin(&session(&home, &clock, "admin"), approved);
        let batch = session(&home, &clock, "alice")
            .eligible_scopes(&approve_by_flag(), &[true, false])
            .expect("alice batch eligibility by a shared key");
        let flags = (batch.short_circuited_empty(), batch.reused_cache());
        (batch.into_entries(), flags)
    });
    assert_eq!(answers[0], answers[1]);
    assert_eq!(
        answers[0].0,
        [(true, Verdict::Denied), (false, Verdict::Eligible)],
        "alice reaches only D1, which is not approved"
    );
}

/// Pages walk distinct keys, so a key several reachable scopes share is
/// listed once and no key is skipped at a page boundary.
#[test]
fn accessible_scopes_pages_each_shared_key_once() {
    let path = temp_home_path("shared-key-pages");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let carol = session(&home, &clock, "carol");
    let pinned = carol.pin_snapshot().unwrap();
    let only_key = carol
        .accessible_scopes(&review_by_flag(), NonZeroUsize::MIN, None)
        .unwrap();
    assert_eq!(only_key.scopes(), &[false]);
    assert_eq!(only_key.total_reachable(), 1);
    approve_as_admin(&session(&home, &clock, "admin"), &["D2", "D4"]);
    // Changing only the reachable field invalidates its key index, while the
    // retained basis continues to disclose the original key.
    let old = pinned
        .accessible_scopes(&review_by_flag(), NonZeroUsize::MIN, None)
        .unwrap();
    assert_eq!(old.scopes(), &[false]);
    assert_eq!(old.total_reachable(), 1);
    let width = NonZeroUsize::new(1).unwrap();
    let mut listed = Vec::new();
    let mut cursor = None;
    loop {
        let page = carol
            .accessible_scopes(&review_by_flag(), width, cursor.as_ref())
            .expect("carol lists her reachable documents by flag");
        assert_eq!(
            page.total_reachable(),
            2,
            "two distinct flags among five documents"
        );
        listed.extend_from_slice(page.scopes());
        cursor = page.next_cursor().copied();
        if !page.has_more() {
            break;
        }
    }
    assert_eq!(listed, [false, true]);
}
