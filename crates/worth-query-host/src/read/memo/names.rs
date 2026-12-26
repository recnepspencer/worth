//! Lineage records validate a resolution. Only its disclosed answers
//! become row inputs to causal inspection.
use super::{Confined, Dependency, Error};
use worth_id::EntityId;
use worth_query_decl::{
    Declares, Entity, Naming, SplitsWith, WorthEntity, WorthNameDiscriminator, WorthNameRole,
    WorthRow,
};
use worth_relational::{EntityName, NameSelection, ResolvedName};

impl<P> Confined<'_, P> {
    /// The disclosed name of a declared row, including a discovered row
    /// when the reading permits dynamic reads.
    pub fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
        self.call.read(|| {
            let row = self
                .snapshot
                .pinned()
                .core
                .lowered
                .layout(entity.table())?
                .name;
            if self.dynamic {
                self.admit_source(row, self.fields.is_none())?;
            } else {
                self.admit(row, Some(entity))?;
            }
            self.call
                .evidence
                .borrow_mut()
                .dependencies
                .insert(Dependency::HeldName(entity));
            let name = self.snapshot.name_of(entity)?;
            if name.is_some() {
                self.record_row(entity);
            }
            Ok(name)
        })
    }

    fn admit_resolution(&self) -> Result<(), Error> {
        if self.fields.is_some()
            || (self.rows.is_some() && !self.dynamic)
            || self.call.suspended.get()
        {
            return Err(Error::OutsideFootprint {
                reading: self.reading,
                row: "persistent name",
            });
        }
        Ok(())
    }

    /// Follow a held name through its disclosed lineage. Requires dynamic
    /// or whole-table reads and declared holder entities. Bind the held
    /// name and any variable selection in the reading's inputs.
    pub fn resolve_name(
        &self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Error> {
        self.call.read(|| {
            self.admit_resolution()?;
            let pinned = self.snapshot.pinned();
            let admit = |id: EntityId| {
                self.admit_source(pinned.core.lowered.layout(id.table())?.name, true)
            };
            let mut track = |key| {
                self.call
                    .evidence
                    .borrow_mut()
                    .dependencies
                    .insert(Dependency::NameRecord(key));
            };
            let found =
                pinned.read(|view| view.resolve_tracked(name, selection, &mut track, &admit))?;
            for &id in targets(&found) {
                self.record_row(id);
            }
            Ok(found)
        })
    }

    /// Resolve a direct child by its declared role and full typed label.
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
        let label = self.call.read(|| {
            self.admit_source(S::Target::ROW_NAME, true)?;
            let lowered = &self.snapshot.pinned().core.lowered;
            Ok(lowered
                .schema
                .split_label(lowered.typed_scheme::<S>()?, role.tag(), side)?)
        })?;
        self.resolve_name(name, NameSelection::TypedSide(&label))
    }
}

fn targets(found: &ResolvedName<EntityId>) -> &[EntityId] {
    match found {
        ResolvedName::Exact(id) => std::slice::from_ref(id),
        ResolvedName::Plural(ids) | ResolvedName::Ambiguous { candidates: ids } => ids,
        ResolvedName::Retired { .. } => &[],
    }
}
