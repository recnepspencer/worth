//! Resolve descriptive correction associations against actual native inventory.
use super::*;
use crate::application_aftermath::{
    resolve_correction_binding, WorthQueryAftermathInstallationDenialKind as AftermathKind,
};
use crate::identity_validation_tests::CONTROL_IDENTIFIERS;
use worth_query_declaration::archive_decode_authority::ARCHIVE_DECODE;
mod authored_identity;
mod disclosure;
mod external_compensation;
mod source_outputs;
use std::{any::TypeId, collections::BTreeMap};
use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_declaration::facade::{
    application_aftermath::*, application_operation::ApplicationMutationBindingDescriptor,
    application_schema::ApplicationSchemaMember, portable_identity::WorthQueryPortableTypeIdentity,
};

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "Type identity and names serve point lookup or diagnostics; canonical order uses declared identity"
)]
fn correction_binding_resolves_exact_native_members_and_rejects_changed_meaning() {
    let source = MutationBinding::descriptor();
    let inventory = BTreeMap::from([(source.identity().to_owned(), &source)]);
    let source_members = members(&source, parts(&source));
    let queries = [disclosure::HistoryBinding::descriptor()];
    let installed = resolve_correction_binding(&source_members, &source, &inventory, &queries)
        .unwrap()
        .unwrap();
    assert_eq!(installed.source_type(), TypeId::of::<MutationBinding>());
    assert_eq!(installed.inverse_type(), TypeId::of::<MutationBinding>());

    for axis in [
        "source-codec",
        "inverse-codec",
        "source-handler",
        "inverse-handler",
        "source-query",
        "inverse-query",
        "inverse-membership",
    ]
    .into_iter()
    .chain(CONTROL_IDENTIFIERS)
    {
        let mut altered = parts(&source);
        match axis {
            invalid if CONTROL_IDENTIFIERS.contains(&invalid) => {
                altered.identity = identity(invalid)
            }
            "source-codec" => {
                let mut description = altered.source.into_parts();
                description.input_identity = identity("different-source-input");
                altered.source = worth_query_declaration::facade::application_operation::ApplicationMutationDescription::from_untrusted_parts(ARCHIVE_DECODE, description);
            }
            "inverse-codec" => {
                let mut description = altered.inverse.into_parts();
                description.result_identity = identity("different-inverse-result");
                altered.inverse = worth_query_declaration::facade::application_operation::ApplicationMutationDescription::from_untrusted_parts(ARCHIVE_DECODE, description);
            }
            "source-handler" => altered.source_handler = "foreign-source-handler".to_owned(),
            "inverse-handler" => altered.inverse_handler = "foreign-inverse-handler".to_owned(),
            "source-query" => altered.source_query = Some("foreign-source-query".to_owned()),
            "inverse-query" => altered.inverse_query = Some("foreign-inverse-query".to_owned()),
            "inverse-membership" => {
                let mut description = altered.inverse.into_parts();
                description.binding_identity = identity("uninstalled-inverse");
                altered.inverse = worth_query_declaration::facade::application_operation::ApplicationMutationDescription::from_untrusted_parts(ARCHIVE_DECODE, description);
            }
            _ => unreachable!(),
        }
        let denial =
            resolve_correction_binding(&members(&source, altered), &source, &inventory, &queries)
                .unwrap_err();
        let cause = denial
            .aftermath_denial()
            .expect("correction binding refusal");
        let expected = if axis == "inverse-membership" {
            AftermathKind::CorrectionInverseBindingNotInstalled
        } else {
            AftermathKind::CorrectionDescriptorMismatch
        };
        assert_eq!(cause.kind(), expected, "{axis}");
        assert_eq!(cause.subject(), source.operation_name());
    }
}

fn parts(source: &ApplicationMutationBindingDescriptor) -> DeclaredCorrectionBindingParts {
    DeclaredCorrectionBindingParts {
        identity: identity("fixture.restore.v1"),
        source: source.description().clone(),
        inverse: source.description().clone(),
        source_handler: source.handler().identity().to_owned(),
        inverse_handler: source.handler().identity().to_owned(),
        source_query: source.source_query_identifier().map(str::to_owned),
        inverse_query: source.source_query_identifier().map(str::to_owned),
        source_output_fields: Vec::new(),
        authored_identity: None,
        completed_external_reconciliation: None,
        disclosure: DeclaredCorrectionDisclosure::of::<MutationSchema, disclosure::HistoryBinding>(
        ),
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "Type identity and names serve point lookup or diagnostics; canonical order uses declared identity"
)]
fn correction_compensation_resolves_its_actual_action_and_refuses_slot_or_authority_drift() {
    let source = MutationBinding::descriptor();
    let inventory = BTreeMap::from([(source.identity().to_owned(), &source)]);
    let queries = [disclosure::HistoryBinding::descriptor()];
    for (slot, authority, expected) in [
        (
            source.operation_name(),
            DeclaredCorrectionAuthority::RuntimeAlone,
            None,
        ),
        (
            "uninstalled-compensation",
            DeclaredCorrectionAuthority::RuntimeAlone,
            Some(AftermathKind::CorrectionMechanismMismatch),
        ),
        (
            source.operation_name(),
            DeclaredCorrectionAuthority::RuntimeWithExternalOwner,
            Some(AftermathKind::CorrectionAuthorityMismatch),
        ),
    ] {
        let contract = PortableApplicationAftermathContract::from_untrusted_fields(
            ARCHIVE_DECODE,
            authority,
            Some(PortableCorrectionMechanism::Compensation(
                DeclaredCompensation::new(
                    slot,
                    DeclaredAftermathPostcondition::BusinessPostcondition {
                        identity: "effect-neutralized".to_owned(),
                    },
                ),
            )),
            None,
        )
        .with_untrusted_correction_binding(
            DeclaredCorrectionBinding::from_untrusted_parts(ARCHIVE_DECODE, parts(&source)),
        );
        let members = [ApplicationSchemaMember::OperationAftermath {
            operation: source.operation_name().to_owned(),
            contract,
        }];
        let result = resolve_correction_binding(&members, &source, &inventory, &queries);
        match expected {
            Some(expected) => assert_eq!(
                result.unwrap_err().aftermath_denial().unwrap().kind(),
                expected,
            ),
            None => {
                let binding = result
                    .unwrap()
                    .expect("the installed compensating action resolves");
                assert_eq!(binding.inverse_type(), TypeId::of::<MutationBinding>());
            }
        }
    }
}

fn members(
    source: &ApplicationMutationBindingDescriptor,
    parts: DeclaredCorrectionBindingParts,
) -> Vec<ApplicationSchemaMember> {
    let demand = PortablePreImageDemand::from_untrusted_fields(
        ARCHIVE_DECODE,
        vec![PortablePreImageLocus::from_untrusted_fields(
            ARCHIVE_DECODE,
            "TestEntity".to_owned(),
            "IdentityAspect".to_owned(),
            "PrincipalIdentityField".to_owned(),
        )],
        64,
    );
    recorded_inverse_members(source, parts, demand)
}

fn recorded_inverse_members(
    source: &ApplicationMutationBindingDescriptor,
    parts: DeclaredCorrectionBindingParts,
    demand: PortablePreImageDemand,
) -> Vec<ApplicationSchemaMember> {
    let inverse = PortableRecordedInverse::from_untrusted_fields(
        ARCHIVE_DECODE,
        source.operation_name().to_owned(),
        DeclaredLoweringCorrespondenceRef::new("fixture.restore.v1"),
        DeclaredAftermathPostcondition::ExactPriorTruth,
        demand,
    );
    vec![ApplicationSchemaMember::OperationAftermath {
        operation: source.operation_name().to_owned(),
        contract: PortableApplicationAftermathContract::from_untrusted_fields(
            ARCHIVE_DECODE,
            DeclaredCorrectionAuthority::RuntimeAlone,
            Some(PortableCorrectionMechanism::RecordedInverse(inverse)),
            None,
        )
        .with_untrusted_correction_binding(
            DeclaredCorrectionBinding::from_untrusted_parts(ARCHIVE_DECODE, parts),
        ),
    }]
}

fn identity(value: &str) -> WorthQueryPortableTypeIdentity {
    WorthQueryPortableTypeIdentity::from_untrusted(ARCHIVE_DECODE, value.to_owned())
}

#[test]
fn correction_binding_requires_its_disclosure_query() {
    let source = MutationBinding::descriptor();
    let inventory = BTreeMap::from([(source.identity().to_owned(), &source)]);
    let members = members(&source, parts(&source));
    let denial = resolve_correction_binding(&members, &source, &inventory, &[]).unwrap_err();
    assert_eq!(
        denial.aftermath_denial().unwrap().kind(),
        AftermathKind::CorrectionDisclosureQueryNotInstalled,
    );
}

#[test]
fn recorded_inverse_requires_authored_identity_for_either_lifecycle_target() {
    use worth_query_declaration::facade::application_schema::ApplicationOperationProgramTarget;

    let source = MutationBinding::descriptor();
    let inventory = BTreeMap::from([(source.identity().to_owned(), &source)]);
    let queries = [disclosure::HistoryBinding::descriptor()];
    for target in [
        ApplicationOperationProgramTarget::Create {
            entity: "TestEntity".to_owned(),
        },
        ApplicationOperationProgramTarget::Delete {
            entity: "TestEntity".to_owned(),
        },
    ] {
        let mut members = members(&source, parts(&source));
        members.push(ApplicationSchemaMember::OperationProgram {
            operation: source.operation_name().to_owned(),
            target,
        });
        let denial =
            resolve_correction_binding(&members, &source, &inventory, &queries).unwrap_err();
        assert_eq!(
            denial.aftermath_denial().unwrap().kind(),
            AftermathKind::AuthoredIdentityRequiredForLifecycleRecordedInverse,
        );
    }
}

#[test]
fn retired_field_capture_refuses_when_it_has_no_authored_retired_output() {
    let source = MutationBinding::descriptor();
    let inventory = BTreeMap::from([(source.identity().to_owned(), &source)]);
    let queries = [disclosure::HistoryBinding::descriptor()];
    let demand = PortablePreImageDemand::from_untrusted_fields(ARCHIVE_DECODE, vec![], 256)
        .with_untrusted_output_fields(PortablePreImageFieldOutput::from_untrusted_fields(
            ARCHIVE_DECODE,
            "retired".to_owned(),
            "TestEntity".to_owned(),
            PreImageOutputFieldCapture::CompleteRetired,
        ));
    let members = recorded_inverse_members(&source, parts(&source), demand);
    let denial = resolve_correction_binding(&members, &source, &inventory, &queries).unwrap_err();
    assert_eq!(
        denial.aftermath_denial().unwrap().kind(),
        AftermathKind::CorrectionRetiredFieldsMismatch,
    );
}
