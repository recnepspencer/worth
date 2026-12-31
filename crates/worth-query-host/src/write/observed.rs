//! An action reads observations with its transaction's tracked authority.
use worth_authz::Ability;
use worth_query_decl::lowering::{Declares, Observed, WorthAction, WorthObservedChannel};
use worth_query_decl::WorthProgram;
use worth_relational::Reader;

use super::Draft;
use crate::{Error, ObservedValue};
use worth_query_decl::EntityId;

impl<P: WorthProgram, A: WorthAction> Draft<'_, P, A> {
    /// Require the current report to remain unchanged and unexpired through
    /// publication. Neither the report nor the dependency is replayed.
    #[inline]
    pub fn require_fresh<C: WorthObservedChannel>(&mut self, subject: EntityId) -> Result<C, Error>
    where
        P: Declares<Observed, C>,
    {
        self.inner.require_fresh::<C>(subject)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn require_fresh<C: WorthObservedChannel>(
        &mut self,
        subject: EntityId,
    ) -> Result<C, Error> {
        if !self.tx.allows_on_branch(Ability::Enter)? || !self.tx.permits(Ability::Read, subject)? {
            return Err(Error::NotFound(subject));
        }
        self.tx.require(Ability::Read, subject);
        self.view.exists(subject)?;
        let audience = self.view.audience();
        let reader = Reader::new(audience.principal()).for_purpose(audience.purpose());
        match self
            .core
            .observation(self.view.branch(), reader, subject, Some(self.tx))?
        {
            ObservedValue::Fresh { value, .. } => Ok(value),
            ObservedValue::Stale { .. } | ObservedValue::Absent => {
                Err(Error::ObservationUnavailable)
            }
        }
    }
}
