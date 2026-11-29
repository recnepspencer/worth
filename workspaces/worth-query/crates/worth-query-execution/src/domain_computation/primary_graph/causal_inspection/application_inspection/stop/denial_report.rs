use super::{
    InspectionAdmissionDenial, InspectionCause, WorthQueryApplicationInspectionDenial as Denial,
    WorthQueryApplicationInspectionResourceRefusal as Resource,
};
use worth_execution::{report::Reportable, ExecutionRequestArrayDenial};
use worth_query_admission::integration::denial_report::DenialDescription;
use worth_query_admission::query_denial_description as describe;

impl Denial {
    pub(super) fn report_cause(&self) -> Option<&dyn Reportable> {
        if let Some(resource) = self.resource_refusal() {
            return match resource {
                Resource::Request(cause)
                | Resource::Array(ExecutionRequestArrayDenial::Request(cause)) => Some(cause),
                Resource::Advancement(cause) => Some(cause),
                Resource::Kernel(cause) => Some(cause),
                Resource::Native(cause) => Some(cause),
                Resource::Lease(cause) => Some(cause),
                Resource::Array(ExecutionRequestArrayDenial::Allocation(cause)) => Some(cause),
                Resource::Memory(_) | Resource::Allocation(_) => None,
            };
        }
        match &self.cause {
            InspectionCause::Advancement(cause) => Some(cause),
            InspectionCause::Selection(cause) => Some(cause),
            InspectionCause::Principal(cause) => Some(cause),
            InspectionCause::Scope(cause) => Some(cause),
            InspectionCause::Query(cause) => Some(cause),
            InspectionCause::Admission(cause) => match cause {
                InspectionAdmissionDenial::RequestControl(cause) => Some(cause),
                InspectionAdmissionDenial::Authorization(cause) => Some(cause),
                InspectionAdmissionDenial::CurrentAuthorization(cause) => Some(cause),
                InspectionAdmissionDenial::Capability(cause) => Some(cause),
                InspectionAdmissionDenial::Scope(cause) => Some(cause),
                InspectionAdmissionDenial::Security(cause) => Some(cause),
                _ => None,
            },
            _ => None,
        }
    }

    fn original_error(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Some(resource) = self.resource_refusal() {
            match resource {
                Resource::Memory(cause) => return Some(cause),
                Resource::Allocation(cause) => return Some(cause),
                _ => {}
            }
        }
        self.report_cause()
            .map(|cause| cause as &dyn std::error::Error)
    }
}

worth_query_admission::query_denial_report!(Denial, denial => {
    if let Some(cause) = denial.report_cause() {
        return DenialDescription::forward(cause);
    }
    if denial.resource_refusal().is_some() {
        return describe!("query.inspection.resource", Exhausted, "The inspection exceeded a resource limit.");
    }
    match &denial.cause {
        InspectionCause::Admission(InspectionAdmissionDenial::ForeignIssuedAccess | InspectionAdmissionDenial::FacetDenied) =>
            describe!("query.inspection.disclosure", Authorization, "The requested inspection cannot be disclosed."),
        InspectionCause::Admission(InspectionAdmissionDenial::MissingGraph | InspectionAdmissionDenial::MissingInspection | InspectionAdmissionDenial::MissingOriginalProjection) =>
            describe!("query.inspection.missing", NotFound, "The requested inspection is unavailable."),
        _ => describe!("query.inspection.unavailable", Unavailable, "The application inspection could not be completed."),
    }
}; denial => denial.original_error());
