use super::{ActionSubject, Schema};
use crate::Error;
use worth_authz::{Audience, Authorizer, Disclosure, FactReader, RowRef};
use worth_id::{SchemaAspectId, TableId};

impl Schema {
    pub(crate) fn is_isolated(&self, aspect: SchemaAspectId) -> bool {
        self.0.isolated.contains(&aspect)
    }

    pub fn has_isolated(&self) -> bool {
        !self.0.isolated.is_empty()
    }

    /// Whether rows use their disclosure owner's cluster, including emitted children.
    pub fn in_disclosure_class(&self, table: TableId) -> bool {
        self.classes().class_of(table).is_some()
    }

    pub fn disclosure_owner_table(&self, table: TableId) -> bool {
        self.classes().class_of(table) == Some(table)
    }

    pub(crate) fn disclosed_output(&self, table: TableId) -> bool {
        self.emitted(table) && self.classes().child(table).is_some()
    }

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

impl Schema {
    /// Even an open pick or standing requires sight of its linked owner
    /// at the same head. The released projection alone grants no such sight.
    pub fn pick_disclosed(
        &self,
        rows: &crate::rows::RowSpace,
        disclosure: &Disclosure<'_>,
        id: worth_id::EntityId,
        aspect: SchemaAspectId,
    ) -> Result<bool, Error> {
        let Some(link) = self.pick_link(aspect) else {
            return Ok(true);
        };
        let Some(owner) = rows.pick_owner(id, link)? else {
            return Ok(false);
        };
        let Some(place) = rows.placement(owner)? else {
            return Ok(false);
        };
        Ok(disclosure
            .row(
                RowRef::new(owner, place.scope),
                &worth_authz::RowShape::new([]),
            )?
            .is_visible())
    }

    pub(crate) fn all_picks_disclosed(
        &self,
        rows: &crate::rows::RowSpace,
        disclosure: &Disclosure<'_>,
        id: worth_id::EntityId,
    ) -> Result<bool, Error> {
        for &aspect in self.0.pick_links.keys() {
            if self.aspect(aspect)?.table() == id.table()
                && !self.pick_disclosed(rows, disclosure, id, aspect)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
