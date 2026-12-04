//! Build the publication envelope from one admitted transition.
use super::super::{
    OutputCurrentnessFacts, WorthQueryApplicationEffectProgram, WorthQueryApplicationRealizedEffect,
};
use super::publication::{PreparedWorkflowAdvance, PreparedWorkflowApprovalProjection};
use crate::domain_computation::primary_graph::workflow::{
    instance::{AdmittedWorkflowTransition, PreparedWorkflowProgressUpdate},
    schema::WorthQueryWorkflowLayout,
};
use crate::domain_computation::provider_session::WorthQueryApplicationEffectPosture;
use worth_query_declaration::facade::application_program::ApplicationProgramRevision;
use worth_query_execution_kernel::facade::PreparedSpecialization;

pub(super) enum TransitionSettlement {
    Terminal,
    Continue {
        progress: PreparedWorkflowProgressUpdate,
        evidence: TransitionEvidence,
    },
}

pub(super) enum TransitionEvidence {
    None,
    Inbound([u8; 32]),
    Approval {
        projection: PreparedWorkflowApprovalProjection,
        identity: [u8; 32],
    },
}

pub(super) fn finish<Schema, Operation, Input, Scope>(
    admitted: AdmittedWorkflowTransition<Schema, Operation, Input, Scope>,
    layout: &WorthQueryWorkflowLayout,
    program_revision: ApplicationProgramRevision,
    effects: Vec<WorthQueryApplicationRealizedEffect>,
    currentness: Option<OutputCurrentnessFacts>,
    settlement: TransitionSettlement,
) -> PreparedWorkflowAdvance<Schema, Operation, Input, Scope> {
    let transition_identity = admitted.identity().to_owned();
    let transition_identity_bytes = *admitted.identity_bytes();
    let instance = admitted.instance();
    let node_path = admitted.node_path().to_owned();
    let (progress_update, evidence, terminal) = match settlement {
        TransitionSettlement::Terminal => (None, TransitionEvidence::None, true),
        TransitionSettlement::Continue { progress, evidence } => (Some(progress), evidence, false),
    };
    let (supporting_identity, approval, approval_identity) = match evidence {
        TransitionEvidence::None => (None, None, None),
        TransitionEvidence::Inbound(identity) => (Some(identity), None, None),
        TransitionEvidence::Approval {
            projection,
            identity,
        } => (None, Some(projection), Some(identity)),
    };
    PreparedWorkflowAdvance::Transition {
        program: PreparedSpecialization::seal_specialized(
            WorthQueryApplicationEffectProgram::from_specialized_effects(
                admitted.into_read_set(),
                WorthQueryApplicationEffectPosture::Platform,
                effects,
                currentness,
            ),
        ),
        program_revision,
        transition_identity,
        transition_identity_bytes,
        transition_identity_locator: layout.transition.identity.clone(),
        assessment_identity_locator: layout.assessment_evidence.identity.clone(),
        instance,
        node_path,
        terminal,
        assessment: None,
        supporting_identity,
        operation_receipt_identity: None,
        progress_update,
        approval,
        approval_identity,
        approval_authentication: None,
        replays: Default::default(),
    }
}
