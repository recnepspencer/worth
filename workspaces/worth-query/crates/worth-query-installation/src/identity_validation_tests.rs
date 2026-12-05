use std::{num::NonZeroU32, sync::Arc};

use worth_foundational_identities::facade::CanonicalDigestId;

use crate::application_aftermath::{
    aftermath_owner_identity_digest, InstalledLoweringCorrespondence,
    WorthQueryAftermathInstallationDenialKind,
};

use crate::domain_operation::{
    WorthQueryDecisionFactFamily, WorthQueryDecisionFactKind, WorthQueryDomainOperationDefinition,
    WorthQueryDomainOperationGraphReadRole, WorthQueryDomainOperationIdentity,
    WorthQueryInstalledInvariantExecutionRequirement, WorthQueryInvariantEnforcement,
    WorthQueryInvariantExecutionContract, WorthQueryOperationGraphAccess,
    WorthQueryOperationGraphParticipation, WorthQueryOperationGraphReadContract,
    WorthQueryOperationInvariantContract, WorthQueryOperationParameterContract,
    WorthQueryOperationParameterField, WorthQueryOperationValueFamily,
    WorthQueryOperationWorkflowContract, WorthQueryValidatedDomainOperation,
};
use crate::generation::WorthQueryInstallationRuntimeIdentity;
use crate::installed_graph_participation::WorthQueryInstalledGraphParticipationAuthority;

pub(crate) const CONTROL_IDENTIFIERS: [&str; 4] = ["a\0b", "a\x1fb", "a\x7fb", "a\u{9f}b"];

#[test]
fn installation_identities_reject_embedded_control_characters() {
    let fact = |identity| {
        WorthQueryDecisionFactFamily::new(identity, WorthQueryDecisionFactKind::ObservedValue)
    };
    let invariant = |slot, family, role, state| {
        WorthQueryInvariantExecutionContract::declared([
            WorthQueryInstalledInvariantExecutionRequirement::new(
                slot,
                family,
                NonZeroU32::MIN,
                WorthQueryInvariantEnforcement::Blocking,
                role,
                [state],
                4,
                8,
            )?,
        ])
    };
    let runtime = WorthQueryInstallationRuntimeIdentity::fresh();
    let provider = Arc::new(());
    let participation = |role, identity, group| {
        WorthQueryInstalledGraphParticipationAuthority::install(
            &runtime,
            role,
            identity,
            false,
            group,
            Arc::clone(&provider),
        )
    };

    assert!(fact("a-b").is_ok());
    assert!(invariant("slot", "family", "graph", "state").is_ok());
    assert!(participation("graph", "provider.v1", Some("group.v1")).is_ok());
    for invalid in CONTROL_IDENTIFIERS {
        assert_eq!(fact(invalid), Err("invalid-decision-fact-family-identity"));
        for result in [
            invariant(invalid, "family", "graph", "state"),
            invariant("slot", invalid, "graph", "state"),
            invariant("slot", "family", invalid, "state"),
            invariant("slot", "family", "graph", invalid),
        ] {
            assert_eq!(result.unwrap_err(), "invalid-invariant-execution-identity");
        }
        assert_eq!(
            participation(invalid, "provider.v1", None).unwrap_err(),
            "invalid-installed-graph-participation-role"
        );
        assert_eq!(
            participation("graph", invalid, None).unwrap_err(),
            "invalid-installed-graph-provider-identity"
        );
        assert_eq!(
            participation("graph", "provider.v1", Some(invalid)).unwrap_err(),
            "invalid-installed-graph-commit-group-identity"
        );
    }
}

#[test]
fn domain_operation_admission_refuses_control_characters_in_authored_identities() {
    let mut valid = crate::domain_computation_workflow_test_support::semantics(
        WorthQueryOperationWorkflowContract::NotRequired,
    );
    let admit = |name, meaning| {
        WorthQueryValidatedDomainOperation::admit(
            WorthQueryDomainOperationDefinition::<(), (), ()>::new(
                WorthQueryDomainOperationIdentity::new(name, 1),
                meaning,
            )
            .into_portable(),
        )
    };
    let parameter = |name: &str| WorthQueryOperationParameterContract::Declared {
        fields: vec![WorthQueryOperationParameterField {
            name: name.to_owned(),
            value_family: WorthQueryOperationValueFamily::Bool,
            required: true,
        }],
    };
    let native_projection = valid.native_projection.clone();
    let graph = |role: &str, owner: &str| WorthQueryOperationGraphReadContract::DeclaredDomain {
        roles: vec![WorthQueryDomainOperationGraphReadRole {
            role: role.to_owned(),
            participation: WorthQueryOperationGraphParticipation::SeparateAuthority {
                role: owner.to_owned(),
            },
            access: WorthQueryOperationGraphAccess::Observe,
            semantic_reads: vec![native_projection.clone()],
        }],
    };
    valid.parameters = parameter("enabled");
    valid.graph_reads = graph("primary", "primary");
    assert!(admit("read-profile", valid.clone()).is_ok());

    for invalid in CONTROL_IDENTIFIERS {
        assert_eq!(
            admit(invalid, valid.clone()).unwrap_err(),
            "empty-operation-name"
        );

        let mut meaning = valid.clone();
        meaning.lowering.family = invalid.into();
        assert_eq!(
            admit("read-profile", meaning).unwrap_err(),
            "empty-lowering-family"
        );

        let mut meaning = valid.clone();
        meaning.parameters = parameter(invalid);
        assert_eq!(
            admit("read-profile", meaning).unwrap_err(),
            "empty-parameter-name"
        );

        let mut meaning = valid.clone();
        meaning.graph_reads = graph(invalid, invalid);
        assert_eq!(
            admit("read-profile", meaning).unwrap_err(),
            "empty-graph-read-role"
        );

        let mut meaning = valid.clone();
        meaning.graph_reads = graph("primary", invalid);
        assert_eq!(
            admit("read-profile", meaning).unwrap_err(),
            "empty-separate-graph-role"
        );

        let mut meaning = valid.clone();
        meaning.invariants = WorthQueryOperationInvariantContract::Declared {
            invariant_slots: vec![invalid.into()],
        };
        assert_eq!(
            admit("read-profile", meaning).unwrap_err(),
            "empty-invariant-slot"
        );
    }
}

#[test]
fn aftermath_owner_and_correspondence_refuse_control_characters_before_binding() {
    let digest = CanonicalDigestId::new([1; 32]);
    let correspondence = |slot| InstalledLoweringCorrespondence::new(slot, digest, 1, digest);
    assert!(aftermath_owner_identity_digest("worth.routing", "geometry", 1, 0).is_ok());
    assert!(correspondence("geometry-inverse.v1").is_ok());
    for invalid in CONTROL_IDENTIFIERS {
        for result in [
            aftermath_owner_identity_digest(invalid, "geometry", 1, 0),
            aftermath_owner_identity_digest("worth.routing", invalid, 1, 0),
        ] {
            assert_eq!(
                result.unwrap_err().kind(),
                WorthQueryAftermathInstallationDenialKind::CanonicalDigestSlotRejected
            );
        }
        assert_eq!(
            correspondence(invalid).unwrap_err(),
            "empty-lowering-correspondence-slot"
        );
    }
}
