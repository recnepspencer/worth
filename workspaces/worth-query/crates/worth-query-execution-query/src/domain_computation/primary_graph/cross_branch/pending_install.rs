//! An install that takes effect only once its Home's World admits head moves
//! through the projection. Only the installing Home holds it.
use super::engine::WorthQueryCrossBranchProjection;
use super::validated::ValidatedCommits;
use worth_query_declaration::facade::cross_branch_projection::WorthCrossBranchProjectionSpec;

/// Confirm after the World installs the projection as its admission; dropped
/// unconfirmed, nothing of the install remains and it may be installed again.
/// A confirmed install is never withdrawn.
#[must_use = "an unconfirmed install is withdrawn when dropped"]
pub struct PendingCrossBranchInstall<'projection, P: WorthCrossBranchProjectionSpec> {
    projection: &'projection WorthQueryCrossBranchProjection<P>,
    confirmed: bool,
}

impl<'projection, P: WorthCrossBranchProjectionSpec> PendingCrossBranchInstall<'projection, P> {
    pub(super) fn new(projection: &'projection WorthQueryCrossBranchProjection<P>) -> Self {
        Self {
            projection,
            confirmed: false,
        }
    }

    /// The World admits every head move through the projection; principals
    /// holding its ability may now read it.
    pub fn confirm(mut self) {
        if let Some(installed) = self.projection.state().installed.as_mut() {
            installed.admitting = true;
        }
        self.confirmed = true;
    }
}

impl<P: WorthCrossBranchProjectionSpec> Drop for PendingCrossBranchInstall<'_, P> {
    fn drop(&mut self) {
        if self.confirmed {
            return;
        }
        let mut state = self.projection.state();
        state.heads = None;
        state.installed = None;
        state.validated = ValidatedCommits::default();
    }
}
