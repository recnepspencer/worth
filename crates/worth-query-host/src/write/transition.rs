//! Program transitions: one authorized, atomic migration commit on a
//! branch, made only by a principal holding the home's declared
//! transition ability on it, and never rebased. A transition migrates the
//! program's rows as a whole, so it is the one writer no action's
//! declaration bounds: the ability it needs is its declaration.

use worth_home::Receipt;
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::Writes;
use worth_query_decl::{lowering::Reads, lowering::WritesField};

use super::Draft;

use crate::home::Home;
use crate::Error;

/// The writer of a program transition: it may write every row of the
/// program, and only a principal holding the home's transition ability
/// on the branch ever runs it.
pub enum Transition {}

impl<T: ?Sized> Reads<T> for Transition {}
impl<T: ?Sized> Writes<T> for Transition {}
impl<E: ?Sized, const F: u16> WritesField<E, F> for Transition {}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// Runs `migrate` as one program-transition commit on `branch` as
    /// `principal`. Refused unless the home was configured with
    /// [`HomeConfig::program_transitions`](crate::HomeConfig::program_transitions)
    /// and `principal` holds that ability on `branch`.
    #[inline]
    pub fn with_program_transition<R>(
        &self,
        principal: EntityId,
        branch: BranchId,
        migrate: impl FnOnce(&mut Draft<'_, P, Transition>) -> Result<R, Error>,
    ) -> Result<(R, Receipt), Error> {
        let core = &self.core;
        core.require_open()?;

        let (answer, receipt) = core.rel.with_program_transition(principal, branch, |tx| {
            let view = tx.view()?;
            let (answer, log) = super::write_in(core, (tx, &view), None, migrate)?;
            super::note(core, tx, principal, log.summary)?;
            Ok::<_, Error>(answer)
        })?;

        Ok((answer, receipt))
    }
}
