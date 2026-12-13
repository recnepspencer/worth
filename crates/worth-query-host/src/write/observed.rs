//! An action reads observations with its transaction's tracked authority.
use worth_authz::Ability;
use worth_query_decl::{Declares, WorthAction, WorthObservedChannel, WorthProgram};
use worth_relational::Reader;

use super::Draft;
use crate::{Error, ObservedValue, PrincipalId};

impl<P: WorthProgram, A: WorthAction> Draft<'_, P, A> {
    /// Require the current report to remain unchanged and unexpired through
    /// publication. Neither the report nor the dependency is replayed.
    pub fn require_fresh<C: WorthObservedChannel>(
        &mut self,
        subject: PrincipalId,
    ) -> Result<C, Error>
    where
        P: Declares<C>,
    {
        if !self.tx.allows_on_branch(Ability::Enter)? || !self.tx.permits(Ability::Read, subject)? {
            return Err(Error::NotFound(subject));
        }
        self.tx.require(Ability::Read, subject);
        self.log.disclosure.rows.entry(subject).or_default();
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
