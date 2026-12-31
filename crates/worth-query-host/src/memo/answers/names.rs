//! Memo reuse compares disclosed resolutions. Only its disclosed answers
//! become row inputs to causal inspection.
use super::{Confined, Error};
use worth_id::EntityId;
use worth_query_decl::{
    lowering::NameField, lowering::SplitsWith, Declares, Entity, EntityRef, FieldRef, Naming,
    WorthEntity, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthRow,
};
use worth_relational::RecordedRead;
use worth_relational::{EntityName, NameSelection, ResolvedName};

impl<P, W> Confined<'_, P, W> {
    /// The disclosed name of a row the recipe declares.
    #[inline]
    pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.inner.name_of(entity)
    }

    /// Track both the authored field and the complete disclosed answer.
    /// A replacement can change the holder while leaving the standing live.
    #[inline]
    pub fn picked<E: WorthEntity, F: NameField, const I: u16>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<crate::Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
    where
        P: Declares<Entity, E>,
        <F::Scheme as WorthNamingScheme>::Target: WorthEntity,
    {
        self.inner.picked(row, field)
    }

    /// Follow a held name through its disclosed lineage, to holders of the
    /// entities the recipe declares. Refused under a field ceiling.
    #[inline]
    pub fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.resolve_stored_name(name.id().to_bytes(), selection)
    }

    /// Verify a stored entity name and follow its disclosed lineage under
    /// the same read restrictions as [`Self::resolve_name`]. A withheld
    /// root is tracked and refused exactly like an absent one.
    #[inline]
    pub fn resolve_stored_name(
        &self,
        bytes: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.inner.resolve_stored_name(bytes, selection)
    }

    /// Resolve a direct child by its declared role and full typed label.
    #[inline]
    pub fn resolve_side<S, D>(
        &self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.resolve_stored_side::<S, D>(name.id().to_bytes(), role, side)
    }

    /// The same from a stored name, as a question carries one. A withheld
    /// root is tracked and refused exactly like an absent one.
    #[inline]
    pub fn resolve_stored_side<S, D>(
        &self,
        bytes: [u8; 32],
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
    {
        self.inner.resolve_side::<S, D>(bytes, role, side)
    }
}

impl super::ConfinedCore<'_> {
    fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.call.read(|| {
            let pinned = self.snapshot.pinned()?;
            let row = pinned.core.lowered.layout(entity.table())?.name();
            self.admit(row)?;
            self.call
                .evidence
                .borrow_mut()
                .observe(pinned, RecordedRead::HeldName(entity));
            let name = self.snapshot.name_of(entity)?;
            if name.is_some() {
                self.record_row(entity);
            }
            Ok(name)
        })
    }

    fn picked<E: WorthEntity, F: NameField, const I: u16>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<crate::Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
    where
        <F::Scheme as WorthNamingScheme>::Target: WorthEntity,
    {
        self.call.read(|| {
            self.admit_resolution()?;
            let pinned = self.snapshot.pinned()?;
            let layout = pinned.core.lowered.layout(row.id().table())?;
            let (standing, _, _) = layout
                .fields()
                .get(field.index())
                .and_then(|f| f.pick())
                .ok_or(worth_query_runtime::error_from_inner(
                    worth_query_runtime::ErrorInner::Undeclared { name: field.name() },
                ))?;
            self.observe_fields(row.id(), &[field.index(), standing])?;
            let cell = self.snapshot.disclosed_field(row, field.index())?;
            let disclosed = cell.as_ref().and_then(worth_authz::DisclosedField::value);
            if let Some(worth_value::Value::Name(name)) = disclosed {
                let target = <F::Scheme as WorthNamingScheme>::Target::ROW_NAME;
                self.admit_source(target, true)?;
                let read = RecordedRead::Resolution(**name, NameSelection::Exact.into());
                self.call.evidence.borrow_mut().observe(pinned, read);
            }
            let result = self.snapshot.picked(row, field)?;
            match &result {
                crate::Picked::Holder(id) => self.record_row(id.id()),
                crate::Picked::Choose(rows) => {
                    for id in rows {
                        self.record_row(id.id());
                    }
                }
                crate::Picked::Cleared | crate::Picked::Gone | crate::Picked::Withheld => {}
            }
            Ok(result)
        })
    }

    fn admit_resolution(&self) -> Result<(), Error> {
        match self.reads.fields {
            Some(_) => Err(self.outside("persistent name")),
            None => Ok(()),
        }
    }

    fn resolve_stored_name(
        &self,
        bytes: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        let name = worth_value::PersistentNameId::from_bytes(bytes);
        self.call.read(|| {
            self.admit_resolution()?;
            let pinned = self.snapshot.pinned()?;
            let admit = |id: EntityId| {
                self.admit_source(pinned.core.lowered.layout(id.table())?.name(), true)
            };
            self.call
                .evidence
                .borrow_mut()
                .observe(pinned, RecordedRead::Resolution(name, selection.into()));
            let found = pinned.read(|view| view.resolve_admitting(name, selection, &admit))?;
            for &id in targets(&found) {
                self.record_row(id);
            }
            Ok(found)
        })
    }

    fn resolve_side<S, D>(
        &self,
        bytes: [u8; 32],
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
    {
        let label = self.call.read(|| {
            self.admit_source(S::Target::ROW_NAME, true)?;
            let lowered = &self.snapshot.pinned()?.core.lowered;
            Ok(lowered
                .schema()
                .split_label(lowered.typed_scheme::<S>()?, role.tag(), side)?)
        })?;
        self.resolve_stored_name(bytes, NameSelection::TypedSide(&label))
    }
}

fn targets(found: &ResolvedName<EntityId>) -> &[EntityId] {
    match found {
        ResolvedName::Exact(id) => std::slice::from_ref(id),
        ResolvedName::Plural(ids) | ResolvedName::Ambiguous { candidates: ids } => ids,
        ResolvedName::Retired { .. } => &[],
    }
}
