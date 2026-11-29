//! Encoding refusal at the authored-stage boundary.
use worth_query_declaration::facade::application_operation::ApplicationMutationIdentityDenial;
use worth_query_declaration::facade::application_schema::{
    ApplicationValueDecodeDenial, ApplicationValueEncodeDenial,
};

#[derive(Debug)]
pub(super) enum StageEncodingDenial {
    Principal(ApplicationValueEncodeDenial),
    RetainedPrincipal(ApplicationValueDecodeDenial),
    Identity(ApplicationMutationIdentityDenial),
}

worth_query_admission::query_denial_report!(
    StageEncodingDenial, "query.edit.encoding", "The authored stage identity could not be encoded.",
    match {
        Self::Principal(cause) => (InvalidInput; cause),
        Self::RetainedPrincipal(cause) => (InvalidInput; cause),
        Self::Identity(cause) => (InvalidInput; cause),
    }
);
