//! Evidence needed to record an output after World has published its commit.
use std::sync::Arc;

use super::rebased_source_facts::RebasedSourceFacts;
use super::{ProductCoordinate, WorthQueryApplicationOutputCorrespondence};
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationIdempotencyBinding;
use crate::domain_computation::primary_graph::request_context::operation_scope_binding::WorthQueryOperationScopeBinding;

pub(crate) struct PerformedOutputCommit<'a> {
    pub(crate) coordinate: ProductCoordinate,
    pub(crate) correspondence: &'a Arc<WorthQueryApplicationOutputCorrespondence>,
    pub(crate) scope: &'a WorthQueryOperationScopeBinding,
    pub(crate) idempotency: WorthQueryApplicationIdempotencyBinding,
    pub(crate) rebased: &'a RebasedSourceFacts,
}
