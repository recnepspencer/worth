use super::{ActionSubject, Schema};
use crate::Error;
use worth_authz::{Audience, Authorizer, Disclosure, FactReader, RowRef};

impl Schema {
    pub(crate) fn observes_subject(
        &self,
        disclosure: &Disclosure<'_>,
        row: RowRef,
    ) -> Result<Option<ActionSubject>, Error> {
        Ok(ActionSubject::observe(&self.0.aspects, disclosure, row)?)
    }

    pub(crate) fn require_action_subject(
        &self,
        facts: &dyn FactReader,
        actor: Audience,
        row: RowRef,
    ) -> Result<ActionSubject, Error> {
        let access = Authorizer::new(facts, self.policy()).access(actor)?;
        self.observes_subject(&Disclosure::at_head(access), row)?
            .ok_or(Error::UnknownEntity(row.entity()))
    }
}
