//! The Native owner seals scoped preparation after checking its complete answer.
use super::*;
#[doc(hidden)]
pub trait ManagedIndexSourcePreparationOwnerPort: Sized {
    fn check_complete(&self, roots: &[PreparedManagedIndexSourceRoot]) -> Result<(), Denial>;
    fn take_read_root(
        &self,
        roots: Vec<PreparedManagedIndexSourceRoot>,
    ) -> Result<(RootPayload, super::super::ManagedIndexSourceChanges), Denial>;
}

impl ManagedIndexSourcePreparationOwnerPort for ManagedIndexSourcePreparation<'_> {
    fn check_complete(&self, roots: &[PreparedManagedIndexSourceRoot]) -> Result<(), Denial> {
        self.check_complete(roots)
    }

    fn take_read_root(
        &self,
        roots: Vec<PreparedManagedIndexSourceRoot>,
    ) -> Result<(RootPayload, super::super::ManagedIndexSourceChanges), Denial> {
        if !self.read_only || roots.len() != 1 {
            return Err(Denial::ForeignSource);
        }
        self.check_complete(&roots)?;
        let root = roots
            .into_iter()
            .next()
            .ok_or(Denial::IncompletePreparation)?;
        Ok((root.proposed.ok_or(Denial::RootUnavailable)?, root.changes))
    }
}
