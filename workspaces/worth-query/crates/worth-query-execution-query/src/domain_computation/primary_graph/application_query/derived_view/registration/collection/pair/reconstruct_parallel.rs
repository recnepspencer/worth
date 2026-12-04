//! Request-owned pair reads with canonical owner projection and atomic retention.

use super::Denial;

use crate::domain_computation::primary_graph::application_query::read_execution::read_plan::ReadPlan;
use crate::domain_computation::primary_graph::application_query::DispatchWitness;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationAuthorizationWorkEvidence;
use crate::domain_computation::primary_graph::application_query::WorthQueryDerivedPairReadPlans;
use crate::domain_computation::primary_graph::value_decode::ValueDecodeState;

use worth_execution::ExecutionRequest;
use worth_foundational::PartitionIdentity;
use worth_proof::CanonicalUniqueVec;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_relational::facade::identity::EntityId;
mod canonical_results;

use super::reconstruction_denial as denial;
mod decode_custody;
mod preparation;

#[cfg(test)]
mod denial_tests;

mod coordination;
