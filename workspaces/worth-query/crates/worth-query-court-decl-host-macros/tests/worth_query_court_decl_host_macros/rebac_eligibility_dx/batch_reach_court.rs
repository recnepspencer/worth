//! End-to-end court for single-pass batch scope eligibility (`eligible_scopes`),
//! branch-pruned keyset-paginated list scoping (`accessible_scopes`), outsider
//! short-circuiting, incremental per-scope cache reuse & invalidation, pinned
//! snapshots, and fork-ceiling intersection.
use std::num::NonZeroUsize;

use worth_query_host::facade::eligibility::{
    WorthQueryAbilityEligibility as Verdict, WorthQueryScopeEligibilityQuestion,
};

use super::program::{open, DOCUMENTS};
use super::*;

fn approve_scopes(
) -> WorthQueryScopeEligibilityQuestion<QmsSchema, Qms, Approve, DocumentId> {
    WorthQueryScopeEligibilityQuestion::new(Qms, Approve::reference(), DocumentFacts::document_id())
}

fn review_scopes(
) -> WorthQueryScopeEligibilityQuestion<QmsSchema, Qms, ReviewDocuments, DocumentId> {
    WorthQueryScopeEligibilityQuestion::new(
        Qms,
        ReviewDocuments::reference(),
        DocumentFacts::document_id(),
    )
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
    assert!(second.reused_cache(), "same snapshot must reuse reach cache");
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
    assert!(erin_batch
        .iter()
        .all(|(_, v)| v == Verdict::Denied));

    // Dave is disabled => every candidate reports Disabled without resolving scopes.
    let dave = session(&home, &clock, "dave");
    let dave_batch = dave
        .eligible_scopes(&approve_scopes(), &candidates)
        .expect("disabled principal batch succeeds");
    assert!(dave_batch.short_circuited_empty());
    assert!(dave_batch
        .iter()
        .all(|(_, v)| v == Verdict::Disabled));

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
    let pinned = carol.snapshot().expect("carol pins snapshot");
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

#[test]
fn fork_ceiling_intersects_eligible_and_accessible_scopes() {
    use worth_query_host::facade::forks::{ForkPrincipalPolicy, ForkSpec};

    let path = temp_home_path("batch-fork-ceiling");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let admin = session(&home, &clock, "admin");
    assign(&admin, "admin-approves-d1", 1, "approver", "D1");
    assign(&admin, "admin-approves-d2", 1, "approver", "D2");
    let fork = admin
        .branches()
        .fork_environment(
            ForkSpec::sandbox("batch-drill").principals(ForkPrincipalPolicy::ImpersonateInSandbox),
        )
        .expect("admin forks");
    let admin_principal = program::principal(&home, &clock, "admin");
    let scope = admin.fresh_scope();
    let in_fork_admin = fork
        .session(&admin_principal, &scope)
        .expect("admin session in fork");
    // Grant alice D2 inside the fork — fork ceiling must withhold D2.
    assign(&in_fork_admin, "fork-alice-d2", 2, "approver", "D2");

    let alice_in_fork_principal = fork
        .impersonate(&admin_principal, program::identity("alice"), &scope)
        .expect("admin impersonates alice");
    let alice_in_fork = fork
        .session(&alice_in_fork_principal, &scope)
        .expect("alice session in fork");
    let width = NonZeroUsize::new(10).unwrap();
    let page = alice_in_fork
        .accessible_scopes(&approve_scopes(), width, None)
        .expect("fork accessible_scopes");
    assert_eq!(
        page.scopes(),
        &["D1".to_owned()],
        "fork-only grant on D2 must be withheld by fork ceiling"
    );
    let batch = alice_in_fork
        .eligible_scopes(&approve_scopes(), &["D1".to_owned(), "D2".to_owned()])
        .expect("fork eligible_scopes");
    assert_eq!(batch.verdict(&"D1".to_owned()), Some(Verdict::Eligible));
    assert_eq!(batch.verdict(&"D2".to_owned()), Some(Verdict::Denied));

    // Revoking alice's D1 grant in live production immediately lowers her inside the fork.
    revoke(&admin, "alice-approves-d1");
    let after_live_revoke = alice_in_fork
        .accessible_scopes(&approve_scopes(), width, None)
        .expect("fork accessible_scopes after live revoke");
    assert!(after_live_revoke.scopes().is_empty());
    assert!(after_live_revoke.short_circuited_empty());
}
