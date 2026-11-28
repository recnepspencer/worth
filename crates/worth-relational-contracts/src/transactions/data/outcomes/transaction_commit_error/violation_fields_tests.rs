use super::*;
use crate::diagnostics::data::DiagnosticCode;
use crate::identity::data::{EntityId, KindId, PartitionId, RelationId};
use crate::publication::bundle::publication_status::PublicationStage;
use crate::transactions::data::outcomes::commit_conflict::CommitConflictOwnerPort as _;
use crate::transactions::data::primitives::EntityReference;
use crate::validation::data::{execution::InvariantClass, results::InvariantViolation};

#[test]
fn conflict_and_publication_borrow_their_original_fields() {
    let source = EntityId::new(PartitionId(3), 12, 2);
    let target = EntityId::new(PartitionId(5), 17, 4);
    let fields = InvariantViolationFields::PartitionIsolation {
        contract_id: "local links".into(),
        relation_kind_id: KindId(7),
        relation_id: Some(RelationId::new(PartitionId(3), 4, 2)),
        source_partition_id: PartitionId(3),
        target_partition_id: PartitionId(5),
        source: EntityReference::Existing(source),
        target: EntityReference::Existing(target),
    };
    let conflict =
        TransactionCommitError::conflict(CommitConflict::new(ConflictClass::InvariantViolation {
            code: DiagnosticCode::InvariantViolation,
            detail: "isolated partitions".into(),
            fields: fields.clone(),
        }));
    let TransactionCommitError::Conflict { error, .. } = &conflict else {
        unreachable!()
    };
    let ConflictClass::InvariantViolation {
        fields: conflict_fields,
        ..
    } = &error.class
    else {
        unreachable!()
    };
    let publication =
        TransactionCommitError::publication(PublicationError::from_invariant_violation(
            PublicationStage::BundleAssembly,
            InvariantViolation {
                class: InvariantClass::CommitBoundary,
                code: DiagnosticCode::InvariantViolation,
                detail: "isolated partitions".into(),
                fields: fields.clone(),
            },
        ));
    let TransactionCommitError::Publication { error, .. } = &publication else {
        unreachable!()
    };
    assert!(std::ptr::eq(
        conflict.invariant_violation_fields().unwrap(),
        conflict_fields
    ));
    assert!(std::ptr::eq(
        publication.invariant_violation_fields().unwrap(),
        &error.invariant_violation().unwrap().fields,
    ));
    assert_eq!(publication.invariant_violation_fields(), Some(&fields));
    assert_eq!(
        origin_denial("non-invariant refusal").invariant_violation_fields(),
        None
    );
}
