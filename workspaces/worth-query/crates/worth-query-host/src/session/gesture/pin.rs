//! Open a read pin after the gesture's root adoption settles.
use super::{OwnedWorkspaceGesture, WorkspaceGestureAdoptDenial, WorkspaceHeadReceipt};
use crate::application_home::WorthQueryApplicationHome;
use crate::program::InstallableProgram;
use crate::session::{
    SessionHome, UndoHeadToken, WorthQueryHostSession, WorthQueryOwnedSessionSnapshot,
};
use std::sync::Arc;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::product::WorthQueryApplicationProductBranchCleanupFailure;

/// A settled gesture and the result of opening its read pin.
#[must_use = "inspect the adoption receipt and pin outcome"]
pub enum WorkspaceGestureAdoption<Schema: ApplicationSchema, Program> {
    AdoptedWithPin {
        receipt: WorkspaceHeadReceipt,
        snapshot: WorthQueryOwnedSessionSnapshot<Schema, Program>,
    },
    /// Adoption committed. Open a fresh read pin using the receipt as the
    /// expected head.
    CommittedWithoutPin(WorkspaceHeadReceipt),
    /// The private fork was unchanged and retired. The receipt names the
    /// parent head that was current when the gesture settled.
    Unchanged {
        receipt: WorkspaceHeadReceipt,
        snapshot: Option<WorthQueryOwnedSessionSnapshot<Schema, Program>>,
        /// The fork is retired. This continuation owns any component cleanup
        /// that needs another request after retirement.
        pending_cleanup: Option<Box<WorthQueryApplicationProductBranchCleanupFailure>>,
    },
}

impl<Schema, Program> OwnedWorkspaceGesture<Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: InstallableProgram<Schema = Schema> + 'static,
{
    /// Adopt a changed gesture as one labeled undo step and try to pin that
    /// exact head. If the fork never advanced, retire it and try to pin
    /// the original parent head without moving it or adding an undo step.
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
        let settled = self.adopt_preview(true).map_err(|denial| *denial)?;
        let receipt = settled.head;
        let session = WorthQueryHostSession {
            home: SessionHome::of_home(&home),
            settings,
        }
        .on_branch(receipt.branch);
        let snapshot = session
            .pin_snapshot()
            .ok()
            .filter(|snapshot| {
                UndoHeadToken::of_read(&snapshot.observation) == receipt.head_token()
            })
            .map(|snapshot| session.clone().into_owned().retain(snapshot));
        Ok(match (settled.changed, snapshot) {
            (false, snapshot) => WorkspaceGestureAdoption::Unchanged {
                receipt,
                snapshot,
                pending_cleanup: settled.pending_cleanup,
            },
            (true, Some(snapshot)) => {
                WorkspaceGestureAdoption::AdoptedWithPin { receipt, snapshot }
            }
            (true, None) => WorkspaceGestureAdoption::CommittedWithoutPin(receipt),
        })
    }
}
