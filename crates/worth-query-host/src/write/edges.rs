//! Operations shared by ordinary drafts and serial ordered stages.
use super::{draft::Placement, EditStage};
use crate::home::Core;
use crate::Error;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    Declares, Entity, Relation, UnboundRelation, WorthEntity, WorthKey, WorthOwned, Writes,
};
use worth_query_decl::EntityRef;
use worth_query_settle::EntityLayout;

/// The layout of `E`, a row inserted standing alone: neither owned by a
/// parent nor a principal's own row.
fn free_standing<E: WorthEntity>(core: &Core) -> Result<&EntityLayout, Error> {
    let layout = core.lowered.layout(E::ENTITY.table())?;
    if layout.owner().is_some() {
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
    Ok(layout)
}

impl<P, A> EditStage<'_, P, A> {
    /// Inserts `row` as a new entity.
    #[inline]
    pub fn insert<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
        &mut self,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.insert::<E>(row)
    }

    /// Inserts `row` as the entity `key` names in the draft's scope,
    /// [`EntityRef::keyed`]: the same row on every branch, so branches
    /// inserting one key with equal fields merge it as one row, and with
    /// different fields conflict field by field. A row the key already
    /// names refuses (a breach of uniqueness where the writer sees it,
    /// `RefusalKind::NotFound` where it does not), and a writer refused the
    /// scope is refused before the key is looked up. Rows disclosed with
    /// an owner are created under it, never by a key.
    #[inline]
    pub fn insert_keyed<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
        &mut self,
        key: &E::Key,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
        E::Key: WorthKey,
    {
        self.inner.insert_keyed::<E>(key, row)
    }

    /// Inserts `row` owned by `parent`: deleting the parent deletes it, and
    /// its owned key is unique under the parent.
    #[inline]
    pub fn insert_owned<E: WorthOwned>(
        &mut self,
        parent: EntityRef<E::Parent>,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.insert_owned::<E>(parent, row)
    }

    /// Deletes row `id`, applying every relation's delete rule.
    #[inline]
    pub fn delete<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
        &mut self,
        id: EntityRef<E>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.inner.delete::<E>(id)
    }

    /// Adds the `R` edge `from` → `to`. Refused for an identifiable
    /// relation, whose edges are written through their rows
    /// (`OpsDraftAdvancedExt::relate_identified`).
    #[inline]
    pub fn relate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.inner.relate::<R>(from, to)
    }

    /// Removes the `R` edge `from` → `to`. Refused for an identifiable
    /// relation, whose edges leave with their rows
    /// (`OpsDraftAdvancedExt::unrelate_identified`).
    #[inline]
    pub fn unrelate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.inner.unrelate::<R>(from, to)
    }
}

impl crate::write::EditStageCore<'_> {
    pub(super) fn insert<E: WorthEntity>(&mut self, row: E) -> Result<EntityRef<E>, Error> {
        let key = row.placement_key()?;
        self.insert_at(row, key.as_ref().map(|bytes| bytes.as_bytes()))
    }

    fn insert_at<E: WorthEntity>(
        &mut self,
        row: E,
        key: Option<&[u8]>,
    ) -> Result<EntityRef<E>, Error> {
        let layout = free_standing::<E>(self.core)?;
        let previous = self.scope;
        if let Some(scope) = E::placement_scope() {
            self.scope = scope;
        }
        let result = match key {
            Some(bytes) => self.place(row, Placement::ByKey(bytes)),
            None => row
                .into_slots()
                .map_err(Error::from)
                .and_then(|slots| self.create(layout, slots, None))
                .and_then(|id| EntityRef::new(id).map_err(Error::from)),
        };
        self.scope = previous;
        result
    }

    pub(super) fn insert_keyed<E: WorthEntity>(
        &mut self,
        key: &E::Key,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        E::Key: WorthKey,
    {
        let encoded = WorthKey::encode_key(key)?;
        if row
            .placement_key()?
            .is_some_and(|declared| declared != encoded)
        {
            return Err(Error::unsupported(
                E::ROW_NAME,
                "explicit key differs from the declared key fields",
            ));
        }
        self.insert_at(row, Some(encoded.as_bytes()))
    }

    /// Creates `row`, which no other row owns, where `placement` names it.
    pub(super) fn place<E: WorthEntity>(
        &mut self,
        row: E,
        placement: Placement<'_>,
    ) -> Result<EntityRef<E>, Error> {
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let entity = self.born(layout, row.into_slots()?, None, placement)?;
        Ok(EntityRef::new(entity)?)
    }

    pub(super) fn insert_owned<E: WorthOwned>(
        &mut self,
        parent: EntityRef<E::Parent>,
        row: E,
    ) -> Result<EntityRef<E>, Error> {
        self.visible(parent.id())?;
        let layout = self.core.lowered.layout(E::ENTITY.table())?;
        let owner = layout.owner().ok_or(Error::unsupported(
            E::ROW_NAME,
            "the entity declares no owner",
        ))?;
        let entity = self.create(layout, row.into_slots()?, Some(parent.id()))?;
        self.tx.relate(owner.relation(), parent.id(), entity)?;
        Ok(EntityRef::new(entity)?)
    }

    /// Refuses deleting an entity or identified relation row — or any owned
    /// child, cascaded source, or identified edge row erased along with it —
    /// when a removed row carries `written_by`-guarded fields, unless the
    /// active action is a listed writer of each guarded field or the field's
    /// current value still equals `initial`.
    ///
    /// For any undisclosed closure member (or withheld guarded field), returns
    /// a single value-independent refusal without reading the stored field
    /// value so a caller cannot probe whether a hidden row's guarded field
    /// moved off `initial`.
    pub(super) fn check_delete_guarded_fields(&mut self, id: EntityId) -> Result<(), Error> {
        let Some(active) = self.active_action else {
            return Ok(());
        };
        let doomed = self.tx.deletion_closure(id)?;
        for member in doomed {
            let Ok(layout) = self.core.lowered.layout(member.table()) else {
                continue;
            };
            let has_unlisted_guard = layout.fields().iter().any(|field| {
                let writers = field.written_by_actions();
                !writers.is_empty() && !writers.contains(&active)
            });
            if !has_unlisted_guard {
                continue;
            }
            let created_here = self.created(member);
            if !created_here && !self.tx.visible(member)? {
                return Err(Error::from(crate::WriteViolation {
                    action: active,
                    entity: layout.name(),
                    field: None,
                    verb: crate::EditVerb::Delete,
                    reason: crate::WriteReason::Guarded,
                }));
            }
            for (index, field) in layout.fields().iter().enumerate() {
                let writers = field.written_by_actions();
                if writers.is_empty() || writers.contains(&active) {
                    continue;
                }
                let at_initial = if field.has_initial() {
                    let slot = layout.slot(index)?;
                    let field_disclosed = created_here
                        || self
                            .tx
                            .disclosed_aspects(member, &[slot.aspect()])?
                            .is_some_and(|flags| flags == [true]);
                    if !field_disclosed {
                        false
                    } else {
                        let current = self
                            .tx
                            .get(member, slot.aspect())?
                            .map(|cell| slot.value(&cell))
                            .transpose()?
                            .flatten();
                        let initial = if field.initializes_actor() {
                            Some(worth_value::Value::Entity(self.actor))
                        } else {
                            field.initial_value()?.flatten()
                        };
                        current == initial
                    }
                } else {
                    false
                };
                if !at_initial {
                    return Err(Error::from(crate::WriteViolation {
                        action: active,
                        entity: layout.name(),
                        field: Some(field.name()),
                        verb: crate::EditVerb::Delete,
                        reason: crate::WriteReason::Guarded,
                    }));
                }
            }
        }
        Ok(())
    }

    pub(super) fn delete<E: WorthEntity>(&mut self, id: EntityRef<E>) -> Result<(), Error> {
        self.visible(id.id())?;
        self.check_delete_guarded_fields(id.id())?;
        self.tx.delete(id.id())?;
        self.log.wrote.insert(super::SlotWrite {
            verb: worth_query_decl::lowering::EditVerb::Delete,
            row: E::ROW_NAME,
            slot: None,
            writer: self.active_action,
            born: false,
            matches_initial: false,
        });
        Ok(())
    }

    pub(super) fn relate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error> {
        let relation = self.anonymous_edge::<R>(
            (from.id(), to.id()),
            worth_query_decl::lowering::EditVerb::Link,
        )?;
        Ok(self.tx.relate(relation, from.id(), to.id())?)
    }

    pub(super) fn unrelate<R: UnboundRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error> {
        let relation = self.anonymous_edge::<R>(
            (from.id(), to.id()),
            worth_query_decl::lowering::EditVerb::Unlink,
        )?;
        Ok(self.tx.unrelate(relation, from.id(), to.id())?)
    }

    /// The kind of `R`, an edge keyed by its endpoints alone, both of
    /// which the writer must see.
    fn anonymous_edge<R: UnboundRelation>(
        &mut self,
        (from, to): (EntityId, EntityId),
        verb: worth_query_decl::lowering::EditVerb,
    ) -> Result<u32, Error> {
        if R::RELATION.is_identifiable() {
            return Err(Error::unsupported(
                R::RELATION.name(),
                "an identified edge follows its row: write it with relate_identified, rewire or unrelate_identified",
            ));
        }
        self.visible(from)?;
        self.visible(to)?;
        self.log.wrote.insert(super::SlotWrite {
            verb,
            row: R::RELATION.name(),
            slot: None,
            writer: self.active_action,
            born: false,
            matches_initial: false,
        });
        self.core
            .lowered
            .relation(R::RELATION.name())
            .map_err(Error::from)
    }
}
