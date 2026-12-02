//! An operation installed without an authorization contract is a program
//! defect, not a storage fault: the open refusal names it at the top level.
use std::error::Error;

use worth_query_declaration::facade::application_schema::ApplicationSchemaComposition;
use worth_query_installation::facade::{
    WorthQueryApplicationOperationInstallationDenial as OperationDenial,
    WorthQueryApplicationOperationInstallationDenialKind as OperationDenialKind,
};

use super::WorthQueryApplicationHomeOpenRefused;

impl<Schema: ApplicationSchemaComposition, Program>
    WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    /// The operation that declares neither abilities, a capability nor
    /// `principal_only`, when that is why the Home did not open.
    pub fn missing_authorization_contract(&self) -> Option<&str> {
        let cause = self.opening_failure().report_cause()?;
        missing_authorization_contract(cause)
    }
}

/// Walks the typed cause chain to the refused operation installation.
pub(crate) fn missing_authorization_contract<'cause>(
    cause: &'cause (dyn Error + 'static),
) -> Option<&'cause str> {
    let mut next = Some(cause);
    while let Some(cause) = next {
        if let Some(denial) = cause.downcast_ref::<OperationDenial>()
            && denial.kind() == OperationDenialKind::MissingAuthorizationContract
        {
            return Some(denial.operation());
        }
        next = cause.source();
    }
    None
}
