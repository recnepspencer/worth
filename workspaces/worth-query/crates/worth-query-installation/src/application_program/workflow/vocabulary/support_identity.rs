use worth_foundational::Sha256Digest;
use worth_query_declaration::facade::application_program::ApplicationProgramRevision;

use super::{
    InstalledWorkflowAdvanceCapability, InstalledWorkflowApproval, InstalledWorkflowAssessment,
    InstalledWorkflowAuthoringCapability, InstalledWorkflowBirth,
    InstalledWorkflowCapabilityBinding, InstalledWorkflowCondition,
    InstalledWorkflowInstanceStartCapability, InstalledWorkflowOperation,
    InstalledWorkflowSuccession, WorthQueryApplicationWorkflowResourceCeiling,
    WorthQueryInstalledApplicationWorkflowSpec,
};

impl<Schema, Spec> WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>
where
    Schema: super::ApplicationSchema,
    Spec: worth_query_declaration::facade::application_program::ApplicationWorkflowSpec<
        Schema = Schema,
    >,
{
    #[doc(hidden)]
    pub const fn support_identity_bytes(&self) -> &[u8; 32] {
        &self.support_identity
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn derive(
    program: &ApplicationProgramRevision,
    vocabulary: &str,
    actor_policy: &worth_query_declaration::facade::application_program::ApplicationWorkflowActorPolicy,
    observation_policy: &worth_query_declaration::facade::application_program::ApplicationWorkflowObservationPolicy,
    authoring: &InstalledWorkflowAuthoringCapability,
    start: &InstalledWorkflowInstanceStartCapability,
    advance: &InstalledWorkflowAdvanceCapability,
    operations: &[InstalledWorkflowOperation],
    births: &[InstalledWorkflowBirth],
    successions: &[InstalledWorkflowSuccession],
    assessments: &[InstalledWorkflowAssessment],
    conditions: &[InstalledWorkflowCondition],
    approvals: &[InstalledWorkflowApproval],
    resources: WorthQueryApplicationWorkflowResourceCeiling,
) -> [u8; 32] {
    let mut entries = vec![
        encoded("program", program.as_bytes()),
        encoded("vocabulary", vocabulary.as_bytes()),
        encoded(
            "actor-policy",
            actor_policy.persistence_identity().as_bytes(),
        ),
        encoded(
            "observation-policy",
            observation_policy.persistence_identity().as_bytes(),
        ),
        capability("authoring", &authoring.binding),
        capability("start", &start.binding),
        capability("advance", &advance.binding),
    ];
    entries.extend(operations.iter().map(|operation| {
        let mut values = vec![
            operation.identifier.to_owned(),
            operation.input_type.as_str().to_owned(),
            operation.binding_identity.to_owned(),
            if operation.requires_workflow_authority {
                "guarded"
            } else {
                "direct"
            }
            .to_owned(),
        ];
        {
            let requirements = operation.reference.workflow_execution_requirements();
            values.push(requirements.persistence_identity());
        }
        match &operation.capability {
            None => values.push("conventional-admission".to_owned()),
            Some((name, identity)) => values.extend([
                "capability-admission".to_owned(),
                name.to_string(),
                identity.as_str().to_owned(),
            ]),
        }
        if let Some(inbound) = &operation.inbound_ref {
            let protocol = inbound.protocol();
            let limits = inbound.limits();
            values.extend([
                inbound.effect().to_owned(),
                protocol.identity().as_str().to_owned(),
                protocol.version().get().to_string(),
                inbound.source_identity().to_owned(),
                limits.maximum_envelope_bytes.get().to_string(),
                limits.maximum_verifier_work.get().to_string(),
                limits.maximum_payload_bytes.get().to_string(),
                limits
                    .maximum_outstanding_dispatch_provenance
                    .get()
                    .to_string(),
                limits.maximum_accepted_occurrences.get().to_string(),
                limits.maximum_accepted_bytes.get().to_string(),
                limits.maximum_concurrent_publications.get().to_string(),
                limits.maximum_discovery_work.get().to_string(),
                limits.replay_window_milliseconds.get().to_string(),
                limits.maximum_cleanup_work.get().to_string(),
            ]);
        }
        fields(
            "operation",
            &values.iter().map(String::as_str).collect::<Vec<_>>(),
        )
    }));
    for birth in births {
        let capability = capability("birth-capability", &birth.capability);
        let mut entry = fields(
            "birth",
            &[birth.binding_identity, birth.role_name, birth.entity_name],
        );
        append_frame(&mut entry, &capability);
        entries.push(entry);
    }
    for succession in successions {
        let capability = capability("succession-capability", &succession.capability);
        let mut entry = fields(
            "succession",
            &[
                succession.binding_identity,
                succession.role_name,
                succession.entity_name,
            ],
        );
        append_frame(&mut entry, &capability);
        entries.push(entry);
    }
    entries.extend(assessments.iter().map(|assessment| {
        fields(
            "assessment",
            &[
                assessment.query_identifier,
                assessment.parameter_type.as_str(),
                assessment.result_type.as_str(),
                assessment.binding_identity,
            ],
        )
    }));
    entries.extend(conditions.iter().map(|condition| {
        fields(
            "condition",
            &[
                condition.query_identifier,
                condition.parameter_type.as_str(),
                condition.result_type.as_str(),
                condition.binding_identity,
            ],
        )
    }));
    entries.extend(
        approvals
            .iter()
            .map(|approval| capability("approval", &approval.binding)),
    );
    let components = resources.component_limits();
    let resource_values = [
        resources.maximum_definition_nodes().to_string(),
        resources.maximum_definition_connections().to_string(),
        resources.maximum_definition_effects().to_string(),
        components.maximum_occurrences().to_string(),
        components.maximum_depth().to_string(),
        components.maximum_node_provenance().to_string(),
        components.maximum_connection_provenance().to_string(),
        components.maximum_port_provenance().to_string(),
        resources.maximum_canonical_bytes().to_string(),
        resources.maximum_live_instances().to_string(),
        resources
            .maximum_retained_transitions_per_instance()
            .to_string(),
        resources.maximum_evidence_bytes().to_string(),
        resources
            .history_reconstruction_budget()
            .maximum_transition_visits()
            .to_string(),
        resources
            .history_reconstruction_budget()
            .maximum_charge_bytes()
            .to_string(),
    ];
    entries.push(fields(
        "resources",
        &resource_values
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    ));
    entries.sort_unstable();
    let mut digest = Sha256Digest::default();
    digest.update(b"worth.query.workflow.installed-support.v2");
    for entry in entries {
        frame(&mut digest, &entry);
    }
    digest.finish()
}

fn capability(label: &str, binding: &InstalledWorkflowCapabilityBinding) -> Vec<u8> {
    let mut value = fields(
        label,
        &[
            binding.identifier,
            binding.capability_type.as_str(),
            binding.operation_identifier,
        ],
    );
    append_frame(&mut value, &binding.installed_identity);
    value
}

fn fields(label: &str, values: &[&str]) -> Vec<u8> {
    let mut encoded = encoded("kind", label.as_bytes());
    for value in values {
        append_frame(&mut encoded, value.as_bytes());
    }
    encoded
}

fn encoded(label: &str, value: &[u8]) -> Vec<u8> {
    let mut encoded = Vec::new();
    append_frame(&mut encoded, label.as_bytes());
    append_frame(&mut encoded, value);
    encoded
}

fn append_frame(target: &mut Vec<u8>, value: &[u8]) {
    target.extend_from_slice(&(value.len() as u64).to_be_bytes());
    target.extend_from_slice(value);
}

fn frame(digest: &mut Sha256Digest, value: &[u8]) {
    digest.update(&(value.len() as u64).to_be_bytes());
    digest.update(value);
}
