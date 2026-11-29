//! Workflow materialization over completed projected reads.
//! These operations stay in the execution-internal facade.

pub use crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::advance::authorize_advance;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::birth::into_required_workflow_birth;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::succession::into_required_workflow_succession;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::advance::materialize_admitted_workflow_transition;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::approval_decision::materialize_workflow_approval;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_definition_program::materialize_workflow_definition_publication;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_definition_program::retirement::materialize_workflow_definition_retirement;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::cancellation::materialize_workflow_instance_cancellation;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::migration::materialize_workflow_instance_migration;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_instance_program::materialize_workflow_instance_start;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_proposal_program::materialize_workflow_proposal;
pub use crate::domain_computation::primary_graph::application_attempt::workflow_transition_program::operation::evidence::resolve_operation_evidence;
