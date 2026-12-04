use worth_query_admission::facade::application_query::WorthQueryAdmittedApplicationQueryParameters;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;

use worth_query_installation::facade::WorthQueryInstalledApplicationQueryIdentity;

use super::super::WorthQueryApplicationQueryControls;

/// The original selector and parameters have passed fresh installed-query,
/// principal, scope, request and parent-meter admission. The selected basis
/// remains owned here until Query read permission and graph work are admitted.
pub struct PreparedApplicationQuerySourceReadmission<'a, Schema> {
    query_identity: WorthQueryInstalledApplicationQueryIdentity,
    parameters: WorthQueryAdmittedApplicationQueryParameters,
    controls: WorthQueryApplicationQueryControls<'a, Schema>,
}

impl<'a, Schema> PreparedApplicationQuerySourceReadmission<'a, Schema> {
    pub fn into_parts(
        self,
    ) -> (
        WorthQueryAdmittedApplicationQueryParameters,
        WorthQueryApplicationQueryControls<'a, Schema>,
    ) {
        (self.parameters, self.controls)
    }

    pub fn into_permission_parts(
        self,
    ) -> (
        WorthQueryInstalledApplicationQueryIdentity,
        WorthQueryAdmittedApplicationQueryParameters,
        WorthQueryApplicationQueryControls<'a, Schema>,
    ) {
        (self.query_identity, self.parameters, self.controls)
    }
}

mod coordination;
