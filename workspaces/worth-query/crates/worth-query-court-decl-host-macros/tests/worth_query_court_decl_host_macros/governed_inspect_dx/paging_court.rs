//! S8: pages, cursors and outcomes a contractor is shown are a function of
//! what it reaches alone.
use std::num::NonZeroUsize;

use worth_foundational::facade::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_host::facade::inspect::{InspectCursor, InspectDenial};

use super::*;

const SHOWN: [&str; 5] = ["BUG-1", "BUG-2", "OPS-1", "OPS-2", "UX-1"];

#[test]
fn a_contractor_pages_alike_two_boards_that_differ_only_in_tasks_it_does_not_reach() {
    let (quiet, busy) = (Board::open(0), Board::open(50));
    let [plain, hiding] = [&quiet, &busy].map(|board| every_page(&board.contractor(), "Task", 2));
    assert_eq!(plain, hiding, "every page, cursor and outcome is alike");
    assert_eq!(plain.len(), 3, "five tasks, two at a time");
    assert_eq!(keys(&plain), SHOWN, "in canonical key order");
    // The confidential tasks sort between the public ones, and exist.
    let whole = keys(&every_page(&busy.owner(), "Task", 256));
    assert_eq!(whole.len(), 55);
    assert!(secret_tasks(50).all(|task| whole.contains(&task)));
}

#[test]
fn every_page_size_shows_a_contractor_the_same_rows_in_the_same_order() {
    let busy = Board::open(50);
    let contractor = busy.contractor();
    for size in [1, 2, 3, 5, 256] {
        assert_eq!(keys(&every_page(&contractor, "Task", size)), SHOWN);
    }
    let last = every_page(&contractor, "Task", 5);
    assert_eq!(last.len(), 1, "a page that holds the rest has no cursor");
}

#[test]
fn a_cursor_altered_or_carried_to_another_entity_is_refused() {
    let board = Board::open(0);
    let owner = board.owner();
    let inspect = owner.inspect();
    let first = inspect.entities("Task", None, limit(2)).unwrap();
    let cursor = first.next_cursor.expect("more tasks follow");
    let next = inspect.entities("Task", Some(&cursor), limit(2)).unwrap();
    assert_eq!(next.rows[0].key, "OPS-1");
    for at in [0, 1, 40, cursor.as_bytes().len() - 1] {
        let mut bytes = cursor.as_bytes().to_vec();
        bytes[at] ^= 1;
        let altered = InspectCursor::from_bytes(bytes);
        assert_eq!(
            inspect.entities("Task", Some(&altered), limit(2)),
            Err(InspectDenial::InvalidCursor)
        );
    }
    let truncated = InspectCursor::from_bytes(cursor.as_bytes()[..16].to_vec());
    assert_eq!(
        inspect.entities("Task", Some(&truncated), limit(2)),
        Err(InspectDenial::InvalidCursor)
    );
    assert_eq!(
        inspect.entities("Sprint", Some(&cursor), limit(2)),
        Err(InspectDenial::InvalidCursor),
        "a cursor names the entity it continues"
    );
}

#[test]
fn a_tight_work_ceiling_fails_or_admits_a_contractor_alike_on_both_boards() {
    let (quiet, busy) = (Board::open(0), Board::open(50));
    let mut outcomes = Vec::new();
    for (ceiling, size) in [(1, 1), (2, 2), (2, 5), (4, 3), (5, 256)] {
        let [plain, hiding] = [&quiet, &busy].map(|board| {
            let ceilinged = board.contractor().with_policy(ceiling_of(ceiling));
            every_page(&ceilinged, "Task", size)
        });
        assert_eq!(plain, hiding, "ceiling {ceiling}, {size} a page");
        outcomes.extend(plain.into_iter().map(|page| page.map(|_| ())));
    }
    assert!(outcomes.contains(&Ok(())), "some page is admitted");
    assert!(
        outcomes.contains(&Err(InspectDenial::BudgetExceeded)),
        "some page exceeds its ceiling: {outcomes:?}"
    );
}

fn ceiling_of(work: u64) -> ExecutionRequestPolicy {
    ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(NonZeroUsize::MIN, None, Some(work)),
    )
}
