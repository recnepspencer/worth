//! An action reads observations with its transaction's tracked authority.
use worth_authz::Ability;
use worth_query_decl::lowering::{Declares, Observed, Reads, WorthAction, WorthObservedChannel};
use worth_query_decl::WorthProgram;
use worth_relational::Reader;

use super::Draft;
use crate::Error;
use worth_query_decl::EntityId;
use worth_query_runtime::ObservedValue;

impl<P: WorthProgram, A: WorthAction> Draft<'_, P, A> {
    #[inline]
    pub(crate) fn require_fresh_inner<C: WorthObservedChannel>(
        &mut self,
        subject: EntityId,
    ) -> Result<C, Error>
    where
        P: Declares<Observed, C>,
        A: Reads<C>,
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
            return Err(Error::not_found_entity(subject));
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
                Err(Error::observation_unavailable())
            }
        }
    }
}
