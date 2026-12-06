//! Shared checkpoint members publish, survive reopen and verify exactly as
//! copied members did; a member whose key does not hash its bytes is refused.
use super::*;
use worth_store::physical_runtime::{
    AnchoredRecordName, AnchoredRecordPublication, AnchoredRecordPublicationFailure,
    PhysicalMutationDeadline, PhysicalRecordOpen, ServingPhysicalRuntime,
};
use worth_store_ordered_journal::facade::{
    OrderedJournalRegistry, RELATIONAL_BRANCH_TRANSITIONS, RELATIONAL_CANONICAL_COMMITS,
};
use worth_store_testkit_store::physical_record_journeys as physical;

fn anchor() -> AnchoredRecordName {
    AnchoredRecordName::new("home.checkpoint").unwrap()
}

fn publish(
    serving: &ServingPhysicalRuntime,
    generation: u64,
    members: Vec<AnchoredRecordMember>,
) -> Result<worth_store::physical_runtime::AnchoredRecordPublished, AnchoredRecordPublicationFailure>
{
    serving.anchored_records().unwrap().publish(
        AnchoredRecordPublication::new(
            anchor(),
            generation,
            b"checkpoint section".to_vec(),
            worth_store_testkit_store::fixture::placement(),
            PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
        )
        .with_members(members),
    )
}

fn reopen(root: &std::path::Path) -> ServingPhysicalRuntime {
    let (format, _, access) = physical::configuration();
    let media = physical::media(root);
    let registry = OrderedJournalRegistry::declare(
        3,
        &[RELATIONAL_CANONICAL_COMMITS, RELATIONAL_BRANCH_TRANSITIONS],
        &["home.checkpoint"],
    )
    .unwrap();
    let admission = PhysicalRecordOpen::new(format, access, physical::durability(&media))
        .with_journal_registry(registry);
    physical::success(media.open_record_store(admission))
}

#[test]
fn shared_checkpoint_members_reopen_with_identical_locators_and_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let serving = crate::cold_source::test_store::initialize(directory.path());
    let (host, budget) = serial(None);
    let execution = &ExecutionRequest::serial(&host);
    // Extent-backed multi-MiB members, an isolated managed index and an
    // inline member, as a Home checkpoint emits them.
    let members = [(1, MIB + 17), (2, 2 * MIB), (3, 64 << 10), (4, 97)]
        .map(|(seed, length)| funded(*execution, seed, length));
    let managed = Some(members[2].locator());
    let (transported, memory) = transport_new(&members, managed, execution).unwrap();
    let published = publish(&serving, 0, transported).unwrap();
    drop(memory);
    let mut expected = members
        .iter()
        .map(|member| member.locator())
        .collect::<Vec<_>>();
    expected.sort();
    let locators = |members: &[AnchoredRecordMemberLocator]| {
        members
            .iter()
            .map(|member| Key {
                sha256: member.sha256(),
                length: member.length(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(locators(published.membership().members()), expected);
    drop(serving.close());

    let serving = reopen(directory.path());
    let records = serving.anchored_records().unwrap();
    let record = records.read(anchor(), 1 << 20).unwrap().unwrap();
    assert_eq!(locators(record.members()), expected);
    for locator in record.members() {
        let bytes = records
            .read_member(anchor(), *locator, 4 * MIB as u64)
            .unwrap();
        let source = members
            .iter()
            .find(|member| member.locator().sha256 == locator.sha256())
            .unwrap();
        assert_eq!(bytes, source_bytes(source).bytes());
    }
    drop(members);
    assert_eq!(
        budget.charged_memory_bytes(),
        0,
        "no transport charge outlives its owner"
    );
}

#[test]
fn shared_member_whose_key_does_not_hash_its_bytes_is_refused_before_any_effect() {
    let directory = tempfile::tempdir().unwrap();
    let serving = crate::cold_source::test_store::initialize(directory.path());
    let (host, _) = serial(None);
    let execution = &ExecutionRequest::serial(&host);
    let honest = funded(*execution, 5, MIB);
    let damaged = funded(*execution, 6, MIB);
    let corrupted = RelationalCheckpointMember::New {
        locator: honest.locator(),
        bytes: source_bytes(&damaged).clone(),
    };
    let members = [funded(*execution, 7, 4096), corrupted];
    let (transported, _memory) = transport_new(&members, None, execution).unwrap();
    let index = transported
        .iter()
        .position(|member| {
            matches!(member, AnchoredRecordMember::Shared { key, .. } if *key == honest.locator().sha256)
        })
        .unwrap();
    assert!(matches!(
        publish(&serving, 0, transported),
        Err(AnchoredRecordPublicationFailure::MemberKeyMismatch { index: refused }) if refused == index
    ));
    assert!(
        serving
            .anchored_records()
            .unwrap()
            .read(anchor(), 1 << 20)
            .unwrap()
            .is_none(),
        "a refused member set publishes nothing"
    );
}
