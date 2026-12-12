//! Operations shared by ordinary drafts and serial ordered stages.
use super::EditStage;
use crate::Error;
use worth_id::EntityId;
use worth_query_decl::{Declares, EntityRef, WorthEntity, WorthOwned, WorthRelation, Writes};
impl<P, A> EditStage<'_, P, A> {
    /// Inserts `row` as a new entity.
    pub fn insert<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error>
    where
        P: Declares<E>,
        A: Writes<E>,
    {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        if layout.owner.is_some() {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "an owned row is inserted with insert_owned under its parent",
            ));
        }
        if E::ENTITY.is_principal() {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "a principal's row is placed with place_principal under the id it was registered as",
            ));
        }
        let entity = self.create(layout, row.into_slots()?, None)?;
        Ok(EntityRef::new(entity)?)
    }

    /// Inserts `row` owned by `parent`: deleting the parent deletes it, and
    /// its owned key is unique under the parent.
    pub fn insert_owned<E: WorthOwned>(
        &mut self,
        parent: EntityRef<E::Parent>,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<E>,
        A: Writes<E>,
    {
        self.visible(parent.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let owner = layout.owner.ok_or(Error::unsupported(
            E::ROW_NAME,
            "the entity declares no owner",
        ))?;
        let entity = self.create(layout, row.into_slots()?, Some(parent.id()))?;
        self.tx.relate(owner.relation, parent.id(), entity)?;
        Ok(EntityRef::new(entity)?)
    }

    /// Deletes row `id`, applying every relation's delete rule.
    pub fn delete<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<(), Error>
    where
        P: Declares<E>,
        A: Writes<E>,
    {
        self.visible(id.id())?;
        self.tx.delete(id.id())?;
        self.log.wrote.insert((E::ROW_NAME, None));
        Ok(())
    }

    /// Adds the `R` edge `from` → `to`. Refused for an identifiable
    /// relation, whose edges are written through their rows
    /// ([`super::Draft::relate_identified`]).
    pub fn relate<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        let relation = self.anonymous_edge::<R>((from.id(), to.id()))?;
        Ok(self.tx.relate(relation, from.id(), to.id())?)
    }

    /// Removes the `R` edge `from` → `to`.
    /// Removes the `R` edge `from` → `to`. Refused for an identifiable
    /// relation, whose edges leave with their rows
    /// ([`super::Draft::unrelate_identified`]).
    pub fn unrelate<R: WorthRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<R>,
        A: Writes<R>,
    {
        let relation = self.anonymous_edge::<R>((from.id(), to.id()))?;
        Ok(self.tx.unrelate(relation, from.id(), to.id())?)
    }
    /// The kind of `R`, an edge keyed by its endpoints alone, both of
    /// which the writer must see.
    fn anonymous_edge<R: WorthRelation>(
        &mut self,
        (from, to): (EntityId, EntityId),
    ) -> Result<u32, Error> {
        if R::RELATION.is_identifiable() {
            return Err(Error::unsupported(
                R::RELATION.name(),
                "an identified edge follows its row: write it with relate_identified, rewire or unrelate_identified",
            ));
        }
        self.visible(from)?;
        self.visible(to)?;
        self.log.wrote.insert((R::RELATION.name(), None));
        self.core.lowered.relation(R::RELATION.name())
    }
}
