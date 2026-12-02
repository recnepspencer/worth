//! What each principal is shown of each kind, and of each record's columns.
use worth_query_host::facade::inspect::{DynamicFieldValue, InspectDenial};

use super::*;

#[test]
fn a_hidden_task_and_a_missing_one_are_alike_unavailable_to_a_contractor() {
    let board = Board::open(50);
    let contractor = board.contractor();
    let inspect = contractor.inspect();
    let hidden = inspect.neighborhood("Task", "EXEC-201", limit(16));
    assert_eq!(hidden, Err(InspectDenial::Unavailable));
    assert_eq!(inspect.neighborhood("Task", "EXEC-999", limit(16)), hidden);
    assert_eq!(
        inspect.neighborhood("Member", "owner", limit(16)),
        hidden,
        "a record of a kind it is not shown is told the same"
    );
    assert!(inspect.neighborhood("Task", "OPS-1", limit(16)).is_ok());
    let owner = board.owner();
    assert!(owner
        .inspect()
        .neighborhood("Task", "EXEC-201", limit(16))
        .is_ok());
    assert_eq!(
        owner.inspect().neighborhood("Task", "EXEC-999", limit(16)),
        Err(InspectDenial::Unavailable)
    );
}

#[test]
fn a_contractor_is_refused_every_kind_no_reach_covers_and_every_keyless_kind() {
    let board = Board::open(0);
    let contractor = board.contractor();
    let inspect = contractor.inspect();
    for (entity, refused) in [
        ("Budget", InspectDenial::DisclosureDenied),
        ("Memo", InspectDenial::DisclosureDenied),
        ("Member", InspectDenial::DisclosureDenied),
        ("Mapping", InspectDenial::DisclosureDenied),
        ("Nothing", InspectDenial::UnknownEntity),
    ] {
        assert_eq!(
            inspect.entities(entity, None, limit(8)),
            Err(refused),
            "{entity}"
        );
    }
    assert_eq!(keys(&every_page(&contractor, "Sprint", 8)), ["sprint-q4"]);

    let owner = board.owner();
    assert_eq!(keys(&every_page(&owner, "Budget", 8)), ["B-1"]);
    assert_eq!(
        keys(&every_page(&owner, "Sprint", 8)),
        ["exec-secret", "sprint-q4"]
    );
    let [memo] = &keys(&every_page(&owner, "Memo", 8))[..] else {
        panic!("one memo");
    };
    assert!(
        memo.starts_with('#') && memo.len() == 33,
        "an opaque handle: {memo}"
    );
    assert!(memo[1..].bytes().all(|byte| byte.is_ascii_hexdigit()));
    let memo_row = row(&owner, "Memo", memo).expect("the memo is shown by its handle");
    assert_eq!(memo_row.fields.values().collect::<Vec<_>>(), [&text(MEMO)]);
}

#[test]
fn fields_of_two_aspects_sharing_a_name_are_kept_apart_and_undisclosed_columns_withheld() {
    let board = Board::open(0);
    let (facts, _) = board.column("Task", "TaskId");
    let labels = board.columns("Task", "Label");
    assert_eq!(labels.len(), 2, "two aspects declare a label: {labels:?}");
    let hours = board.column("Task", "Hours");
    let owner = row(&board.owner(), "Task", "OPS-1").expect("the owner is shown OPS-1");
    let contractor = row(&board.contractor(), "Task", "OPS-1").expect("as is the contractor");
    for shown in [&owner, &contractor] {
        for label in &labels {
            let held = if label.0 == facts {
                "facts-OPS-1"
            } else {
                "notes-OPS-1"
            };
            assert_eq!(shown.fields.get(label), Some(&text(held)), "{label:?}");
        }
        assert!(
            !format!("{shown:?}").contains("EntityId"),
            "no identity is shown"
        );
    }
    assert_eq!(owner.fields.get(&hours), Some(&DynamicFieldValue::U64(3)));
    assert!(
        !contractor.fields.contains_key(&hours),
        "hours are not disclosed"
    );
    assert_eq!(contractor.fields.len(), owner.fields.len() - 1);
    let declared = ["TaskId", "Label", "Hours"].map(|field| board.columns("Task", field));
    let declared: Vec<_> = declared.into_iter().flatten().collect();
    assert!(
        owner.fields.keys().all(|key| declared.contains(key)),
        "{owner:?}"
    );
}

#[test]
fn a_keyless_handle_names_a_record_only_in_the_home_that_issued_it() {
    let (first, second) = (Board::open(0), Board::open(0));
    let [issued, other] = [&first, &second].map(|board| {
        let shown = keys(&every_page(&board.owner(), "Memo", 8));
        let [memo] = &shown[..] else {
            panic!("one memo: {shown:?}");
        };
        memo.clone()
    });
    assert_ne!(issued, other, "two Homes of one program issue distinct handles");
    let here = first.owner().inspect().neighborhood("Memo", &issued, limit(8));
    assert!(here.is_ok(), "the issuing Home names it: {here:?}");
    assert_eq!(
        second.owner().inspect().neighborhood("Memo", &issued, limit(8)),
        Err(InspectDenial::Unavailable),
        "another Home's handle names nothing"
    );
}
