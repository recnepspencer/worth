//! Phase-bound constructor on `SourceFactExpansionControl`.

use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_lineage::facade::ports::SourceExpectationDenialInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use crate::domain_computation::primary_graph::application_query::observed_source::fact_conversion::SourceFactExpansionControl;
use {
    crate::domain_computation::primary_graph::{
        WorthQueryPrimaryGraphApplicationRuntime, WorthQuerySourceExpectationDenial,
        WorthQuerySourceExpectationDenialKind,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub trait SourceFactExpansionControlExt<'request, 'authority>: Sized {
    fn for_phase<S: worth_query_installation::facade::ApplicationSchema>(
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        phase: &'request WorthQueryAdvancementPhase<'authority>,
        request: Option<&'request WorthQueryRequestScope>,
        subject: &str,
    ) -> Result<Self, WorthQuerySourceExpectationDenial>;
}

impl<'request, 'authority> SourceFactExpansionControlExt<'request, 'authority>
    for SourceFactExpansionControl<'request, 'authority>
{
    fn for_phase<S: worth_query_installation::facade::ApplicationSchema>(
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        phase: &'request WorthQueryAdvancementPhase<'authority>,
        request: Option<&'request WorthQueryRequestScope>,
        subject: &str,
    ) -> Result<Self, WorthQuerySourceExpectationDenial> {
        let execution =
            execution_request_for(phase, &runtime.runtime.product_runtime).map_err(|_| {
                WorthQuerySourceExpectationDenial::from_kind_and_subject(
                    WorthQuerySourceExpectationDenialKind::ForeignOperation,
                    subject,
                )
            })?;
        Ok(Self::in_request(execution, request))
    }
}
