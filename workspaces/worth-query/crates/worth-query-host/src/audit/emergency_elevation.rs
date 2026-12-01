//! Principal-attributed emergency access evidence for the Home trail.

use worth_execution::ExecutionRequest;
use worth_query_execution::facade::{
    application_home_integration::attach_emergency_elevation_audit,
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
};

use crate::audit::BranchAuditOperation;

pub(crate) struct EmergencyElevationUse<'a> {
    pub(crate) issuer: &'a str,
    pub(crate) subject: &'a str,
    pub(crate) branch: &'a str,
    pub(crate) refusal: Option<&'a str>,
}

impl EmergencyElevationUse<'_> {
    pub(crate) const fn operation(&self) -> BranchAuditOperation {
        BranchAuditOperation::UseEmergencyElevation
    }
}

pub(crate) fn attach<Schema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    write: impl Fn(&ExecutionRequest<'_, '_>, EmergencyElevationUse<'_>) -> bool + Send + Sync + 'static,
) {
    attach_emergency_elevation_audit(graph, move |execution, principal, branch, refusal| {
        write(
            execution,
            EmergencyElevationUse {
                issuer: principal.issuer(),
                subject: principal.subject(),
                branch,
                refusal,
            },
        )
    });
}
