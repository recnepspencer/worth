//! Host allocation and native execution consults for a single warm page.
use std::num::NonZeroUsize;

use worth_execution::with_request_consult_observer_for_test;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::eligibility::WorthQueryScopeEligibilityQuestion;

use crate::rebac_eligibility_dx::{
    program,
    schema::{DocumentFacts, Qms, ReviewDocuments},
};

fn page_cost(total: usize) -> (usize, usize, usize) {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open_with_reachable_documents(&clock, total);
    let carol = home.session(program::principal(&home, &clock, "carol"));
    let question = WorthQueryScopeEligibilityQuestion::new(
        Qms,
        ReviewDocuments::reference(),
        crate::rebac_eligibility_dx::schema::DocumentRow::COL.document_id,
    );
    let width = NonZeroUsize::new(10).unwrap();
    let first = carol.accessible_scopes(&question, width, None).unwrap();
    assert_eq!(first.total_reachable(), total);
    let cursor = first.next_cursor().unwrap();
    assert_eq!(cursor, "key-0004");
    let mut consults = 0;
    let mut page = None;
    let (calls, bytes) = super::measure(|| {
        let (result, steps) = with_request_consult_observer_for_test(
            |_| {},
            || carol.accessible_scopes(&question, width, Some(cursor)),
        );
        page = Some(result.unwrap());
        consults = steps;
    });
    let page = page.unwrap();
    assert!(page.reused_cache());
    assert_eq!(page.total_reachable(), total);
    assert_eq!(page.scopes().len(), width.get());
    assert!(page.has_more());
    (calls, bytes, consults)
}

#[test]
fn scope_keyset_page_cost_stays_flat_as_reach_grows() {
    let small = page_cost(100);
    let large = page_cost(1000);
    println!("100 scopes {small:?}, 1000 scopes {large:?} (allocations, bytes, consults)");
    assert!(small.0 > 0 && small.1 > 0 && small.2 > 0);
    assert!(
        large.0 * 100 <= small.0 * 115,
        "allocation calls: {small:?} → {large:?}"
    );
    assert!(
        large.1 * 100 <= small.1 * 115,
        "allocation bytes: {small:?} → {large:?}"
    );
    assert!(
        large.2 * 100 <= small.2 * 115,
        "native consults: {small:?} → {large:?}"
    );
}
