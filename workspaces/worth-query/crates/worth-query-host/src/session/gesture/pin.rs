//! Open a read pin after the gesture's root adoption settles.
use super::{OwnedWorkspaceGesture, WorkspaceGestureAdoptDenial, WorkspaceHeadReceipt};
use crate::application_home::WorthQueryApplicationHome;
use crate::program::InstallableProgram;
use crate::session::{SessionHome, WorthQueryHostSession, WorthQueryOwnedSessionSnapshot};
use std::sync::Arc;
use worth_query_declaration::facade::application_schema::ApplicationSchema;

/// A committed gesture and the result of opening its read pin.
#[must_use = "inspect the adoption receipt and pin outcome"]
pub enum WorkspaceGestureAdoption<Schema: ApplicationSchema, Program> {
    AdoptedWithPin {
        receipt: WorkspaceHeadReceipt,
        snapshot: WorthQueryOwnedSessionSnapshot<Schema, Program>,
    },
    /// Adoption committed. Open a fresh read pin using the receipt as the
    /// expected revision.
    CommittedWithoutPin(WorkspaceHeadReceipt),
}

impl<Schema, Program> OwnedWorkspaceGesture<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: InstallableProgram<Schema = Schema> + 'static,
{
    /// Adopt the gesture as one labeled undo step and try to pin the exact
    /// adopted revision for reads beyond this call.
    ///
    /// Adoption uses the same parent-head check as [`Self::adopt`] and returns
    /// the gesture on refusal. Once it commits, a refused or moved read basis
    /// yields [`WorkspaceGestureAdoption::CommittedWithoutPin`].
    pub fn adopt_and_pin(
        self,
    ) -> Result<WorkspaceGestureAdoption<Schema, Program>, (Self, WorkspaceGestureAdoptDenial)>
    {
        let home = WorthQueryApplicationHome::lend(Arc::clone(&self.home));
        let settings = self.settings.clone();
        let receipt = self.adopt()?;
        let session = WorthQueryHostSession {
            home: SessionHome::of_home(&home),
            settings,
        }
        .on_branch(receipt.branch);
        let snapshot = match session.pin_snapshot() {
            Ok(snapshot) if snapshot.selected_commit() == &receipt.commit => snapshot,
            _ => return Ok(WorkspaceGestureAdoption::CommittedWithoutPin(receipt)),
        };
        Ok(WorkspaceGestureAdoption::AdoptedWithPin {
            receipt,
            snapshot: session.clone().into_owned().retain(snapshot),
        })
    }
}
