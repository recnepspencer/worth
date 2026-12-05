//! An actual Native checkpoint carries the committed record's format contract.
use super::fixture::*;
use worth_foundational::facade::{
    AspectContract, AspectShape, BoundaryProtocolIdentity, BoundaryProtocolVersion,
    CanonicalRecordFormat, StructAspectShape,
};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational::facade::{
    durability::{RecoveryFailureClass, RelationalRecoveryStop},
    identity::KindId,
    schema::RelationalSchemaRegistry,
};

const RECORD: BoundaryProtocolIdentity = BoundaryProtocolIdentity::new("court.authored-document");

#[test]
fn checkpoint_readmits_its_committed_record_only_with_the_original_format() {
    let request = super::serial_request();
    let execution = &worth_execution::ExecutionRequest::serial(&request);
    let (source, _) = installed_with(record_schema(1), Vec::new());
    let authored = create(execution, &source, 1, "authored", SOURCE_VALUE, None);
    let source_commit = source.history().historical_latest_commit();
    assert!(source_commit.is_some());
    let original_value = protected_payload(execution, &source, authored);
    let checkpoint = capture(execution, &source);
    let original_bytes = checkpoint.bytes().to_vec();

    let (mut original_format, _) = installed_with(record_schema(1), Vec::new());
    original_format
        .durability_recovery()
        .restore_native_checkpoint(
            execution,
            &checkpoint,
            worth_testkit_relational::cold_recovery::members_source(&checkpoint),
        )
        .expect("the matching codec must readmit the committed checkpoint");
    assert_eq!(
        original_format.history().historical_latest_commit(),
        source_commit
    );
    assert_eq!(
        protected_payload(execution, &original_format, authored),
        original_value
    );

    let (mut required_format, _) = installed_with(record_schema(2), Vec::new());
    let target_before = required_format.runtime_instance_id();
    let stop = required_format
        .durability_recovery()
        .restore_native_checkpoint(
            execution,
            &checkpoint,
            worth_testkit_relational::cold_recovery::members_source(&checkpoint),
        )
        .unwrap_err();
    let RelationalRecoveryStop::Durability(error) = stop else {
        panic!("expected a durability refusal, got {stop:?}");
    };
    assert_eq!(
        error.class,
        RecoveryFailureClass::RequiredRecordFormat {
            record: RECORD,
            found: BoundaryProtocolVersion::new(1),
            required: BoundaryProtocolVersion::new(2),
        }
    );
    assert_eq!(required_format.runtime_instance_id(), target_before);
    assert!(required_format
        .history()
        .historical_latest_commit()
        .is_none());
    assert_eq!(checkpoint.bytes(), original_bytes);
    assert_eq!(source.history().historical_latest_commit(), source_commit);
    assert_eq!(
        protected_payload(execution, &source, authored),
        original_value
    );
}

fn record_schema(version: u8) -> RelationalSchemaRegistry {
    let schema = registry(1);
    let mut registration = schema.entity_registration(KindId(1)).unwrap().clone();
    let binding = &mut registration.aspect_contract_declarations.aspects[0];
    let contract = &binding.contract;
    let AspectShape::Struct(shape) = contract.shape() else {
        unreachable!("document carrier is a struct")
    };
    let field = shape.fields()[0].clone().with_record_codec(
        CanonicalDigestId::new([version; 32]),
        CanonicalRecordFormat {
            record: RECORD,
            version: BoundaryProtocolVersion::new(u32::from(version)),
        },
    );
    binding.contract = AspectContract::struct_aspect(
        contract.key().clone(),
        contract.identity(),
        contract.revision(),
        StructAspectShape::new([field]).unwrap(),
    );
    RelationalSchemaRegistry::new()
        .register_entity_kind(registration)
        .unwrap()
}
