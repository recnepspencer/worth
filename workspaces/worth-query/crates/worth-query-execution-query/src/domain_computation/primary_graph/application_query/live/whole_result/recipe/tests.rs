//! The whole-result footprint keeps every distinct retained fact through
//! deduplication: one member's group membership never stands in for
//! another's.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::fact::persistent_group::{
    PersistentGroupAnswer, PersistentGroupRead, PersistentGroupSubject,
};
use crate::domain_computation::primary_graph::application_query::observed_source::member_groups::WorthQueryObservedMemberGroups;

fn member(byte: u8, group: u8) -> Fact {
    WorthQueryObservedMemberGroups {
        member: [byte; 32],
        kind: "Member".into(),
        groups: vec![("Loop".into(), [group; 32])],
    }
    .fact()
}

fn group_read(byte: u8) -> Fact {
    Fact::PersistentGroup {
        read: PersistentGroupRead {
            group_kind: "Loop".into(),
            member_kind: "Member".into(),
            subject: PersistentGroupSubject::Member([byte; 32]),
        },
        answer: PersistentGroupAnswer::Member(None),
    }
}

fn retain(facts: Vec<Fact>) -> Vec<Fact> {
    use worth_execution::{CancellationToken, ExecutionRequest, SerialRequest};
    use worth_query_admission::facade::authenticated_principal::{
        WorthQueryAdmissionClock, WorthQueryCancellationSource,
    };
    let request = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        WorthQueryAdmissionClock::system(),
    );
    let serial = SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        CancellationToken::new(),
        None,
    );
    retain_unique_observations(&ExecutionRequest::serial(&serial), &request, facts)
        .ok()
        .expect("ordinary fixture admission")
}

#[test]
fn every_named_row_members_group_membership_survives_deduplication() {
    let facts = vec![member(2, 9), member(1, 9), member(2, 9), member(3, 7)];
    assert_eq!(
        retain(facts),
        vec![member(2, 9), member(1, 9), member(3, 7)]
    );
}

#[test]
fn distinct_group_reads_and_name_history_never_collapse_into_each_other() {
    let facts = vec![group_read(2), member(1, 9), group_read(1), group_read(2)];
    let facts = retain(facts);
    assert_eq!(facts.len(), 3, "{facts:?}");
    assert!(facts.contains(&group_read(1)) && facts.contains(&group_read(2)));
    assert!(facts.contains(&member(1, 9)));
}
