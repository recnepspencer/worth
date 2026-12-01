//! Every kind of record the workflow engine keeps.
use worth_relational::facade::identity::KindId;

use super::layout::WorkflowLayoutFields;

impl WorkflowLayoutFields {
    /// What a lineage authors: its definitions, their nodes and their connections.
    pub const fn authored_entity_kinds(&self) -> [KindId; 4] {
        [
            self.lineage.entity_kind,
            self.definition.entity_kind,
            self.node.entity_kind,
            self.connection.entity_kind,
        ]
    }

    /// What one instance is: itself, its transitions and what they recorded.
    pub const fn instance_entity_kinds(&self) -> [KindId; 9] {
        [
            self.instance.entity_kind,
            self.transition.entity_kind,
            self.proposal.entity_kind,
            self.proposal_coverage.entity_kind,
            self.assessment_evidence.entity_kind,
            self.approval.entity_kind,
            self.evidence_dependency.entity_kind,
            self.captured_input.entity_kind,
            self.operation_output.entity_kind,
        ]
    }

    pub const fn authored_relation_kinds(&self) -> [KindId; 7] {
        [
            self.current_definition_relation,
            self.lineage_definition_relation,
            self.definition_node_relation,
            self.definition_connection_relation,
            self.definition_start_relation,
            self.connection_source_relation,
            self.connection_target_relation,
        ]
    }

    pub const fn instance_relation_kinds(&self) -> [KindId; 20] {
        [
            self.instance_lineage_relation,
            self.live_instance_lineage_relation,
            self.instance_definition_relation,
            self.instance_subject_relation,
            self.instance_transition_relation,
            self.transition_node_relation,
            self.transition_proposal_relation,
            self.proposal_coverage_relation,
            self.transition_assessment_evidence_relation,
            self.transition_approval_relation,
            self.approval_proposal_relation,
            self.approval_evidence_relation,
            self.evidence_dependency_relation,
            self.instance_migrated_from_relation,
            self.instance_succeeded_from_relation,
            self.instance_prior_effect_relation,
            self.captured_input.membership,
            self.captured_input.resource,
            self.operation_output.membership,
            self.operation_output.target,
        ]
    }

    pub fn owns_entity_kind(&self, kind: KindId) -> bool {
        self.authored_entity_kinds().contains(&kind) || self.instance_entity_kinds().contains(&kind)
    }

    pub fn owns_relation_kind(&self, kind: KindId) -> bool {
        self.authored_relation_kinds().contains(&kind)
            || self.instance_relation_kinds().contains(&kind)
    }
}
