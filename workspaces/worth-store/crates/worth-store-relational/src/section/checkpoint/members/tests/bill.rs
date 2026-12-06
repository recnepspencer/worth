//! The transport bills exactly what it newly retains: its member table, and
//! payload only where no owner already funds it.
use super::*;
use worth_execution::{LeaseDenial, MemoryLimitDenial, WorkCeilingDenial};

/// The bytes a refused reservation asked for.
fn refused_request(denial: &WorkCeilingDenial) -> Option<u64> {
    match denial {
        WorkCeilingDenial::Admission(LeaseDenial::MemoryExhausted(
            MemoryLimitDenial::Capacity { requested, .. },
        )) => Some(*requested),
        _ => None,
    }
}

#[test]
fn shared_transport_admits_a_checkpoint_the_copying_transport_refused() {
    // One request funds an 8 x 4 MiB checkpoint and then its transport, as
    // Home checkpoint preparation does, with 2 MiB of headroom left.
    let (count, length) = (8, 4 * MIB);
    let (host, budget) = serial(Some((count * length + 2 * MIB) as u64));
    let execution = &ExecutionRequest::serial(&host);
    let members = (0..count)
        .map(|seed| funded(*execution, seed as u8, length))
        .collect::<Vec<_>>();
    let managed = Some(members[3].locator());
    let checkpoint_charge = budget.charged_memory_bytes();

    // Red: the former second copy and its bill do not fit.
    let copying_bill = table(count) + (count * length) as u64;
    let refused = execution.reserve_retained_memory(copying_bill).unwrap_err();
    assert_eq!(refused_request(&refused), Some(copying_bill), "{refused:?}");
    assert_eq!(budget.charged_memory_bytes(), checkpoint_charge);

    // Green: the shared transport bills only its member table.
    let (transported, memory) = transport_new(&members, managed, execution).unwrap();
    assert_eq!(
        memory.as_ref().map(|memory| memory.bytes()),
        Some(table(count))
    );
    assert_eq!(
        budget.charged_memory_bytes(),
        checkpoint_charge + table(count)
    );
    assert_eq!(copied_bytes(&members, managed, &transported), 0);

    drop((transported, memory));
    assert_eq!(budget.charged_memory_bytes(), checkpoint_charge);
}

#[test]
fn transport_bills_unfunded_member_bytes_once_and_refuses_below_that_bill() {
    let (funder, _) = serial(None);
    let funded_member = funded(ExecutionRequest::serial(&funder), 1, 4 * MIB);
    let external_member = external(2, 4 * MIB);

    // Under the same 2 MiB budget, funded bytes need only the table...
    let (host, budget) = serial(Some(2 * MIB as u64));
    let execution = &ExecutionRequest::serial(&host);
    let members = std::slice::from_ref(&funded_member);
    let (transported, memory) = transport_new(members, None, execution).unwrap();
    assert_eq!(memory.as_ref().map(|memory| memory.bytes()), Some(table(1)));
    drop((transported, memory));
    assert_eq!(budget.charged_memory_bytes(), 0);

    // ...while unadmitted bytes the transport keeps alive are billed in full
    // and refused before any member is emitted, leaving no charge behind.
    let members = std::slice::from_ref(&external_member);
    let Err(Denial::Execution(refused)) = transport_new(members, None, execution) else {
        panic!("unfunded member bytes must not ride for free");
    };
    assert_eq!(
        refused_request(&refused),
        Some(table(1) + 4 * MIB as u64),
        "{refused:?}"
    );
    assert_eq!(budget.charged_memory_bytes(), 0);

    // With room for that single bill, the external bytes still are not copied.
    let (roomy, budget) = serial(Some(8 * MIB as u64));
    let execution = &ExecutionRequest::serial(&roomy);
    let (transported, memory) = transport_new(members, None, execution).unwrap();
    assert_eq!(
        memory.as_ref().map(|memory| memory.bytes()),
        Some(table(1) + 4 * MIB as u64)
    );
    assert_eq!(copied_bytes(members, None, &transported), 0);
    drop((transported, memory));
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn transport_bill_and_copies_are_flat_from_1x_to_10x_member_bytes() {
    let (funder, _) = serial(None);
    let bill = |length: usize| {
        let members = (0..4)
            .map(|seed| funded(ExecutionRequest::serial(&funder), seed, length))
            .collect::<Vec<_>>();
        let managed = Some(members[0].locator());
        let (host, budget) = serial(None);
        let execution = &ExecutionRequest::serial(&host);
        let (transported, memory) = transport_new(&members, managed, execution).unwrap();
        let copied = copied_bytes(&members, managed, &transported);
        let billed = memory.as_ref().map_or(0, |memory| memory.bytes());
        assert_eq!(budget.charged_memory_bytes(), billed);
        (billed, copied)
    };
    let one = bill(MIB / 4);
    let ten = bill(10 * MIB / 4);
    assert_eq!(one, (table(4), 0));
    assert_eq!(ten, one, "member bytes add no bill and no copy");
}

#[test]
fn carried_members_stay_carried_and_a_missing_carried_member_is_refused() {
    let (host, budget) = serial(None);
    let execution = &ExecutionRequest::serial(&host);
    let carried = RelationalCheckpointMember::Carried {
        locator: Key {
            sha256: [9; 32],
            length: 3,
        },
    };
    assert!(matches!(
        transport_new(std::slice::from_ref(&carried), None, execution),
        Err(Denial::MissingCarriedMember)
    ));
    assert_eq!(budget.charged_memory_bytes(), 0);
}
