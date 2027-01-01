//! Memo reuse compares disclosed resolutions. Only its disclosed answers
//! become row inputs to causal inspection.
use super::Error;
use crate::read::Picked;
use worth_id::EntityId;
use worth_query_decl::lowering::{
    FieldRef, NameField, SplitsWith, WorthEntity, WorthNameDiscriminator, WorthNameRole,
    WorthNamingScheme, WorthRow,
};
use worth_query_decl::EntityRef;
use worth_relational::RecordedRead;
use worth_relational::{EntityName, NameSelection, ResolvedName};

impl super::Recording<'_> {
    pub(in crate::read) fn name_of(&self, entity: EntityId) -> Result<Option<EntityName>, Error> {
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

    pub(crate) fn picked<E: WorthEntity, F: NameField, I>(
        &self,
        row: EntityRef<E>,
        field: FieldRef<E, F, I>,
    ) -> Result<Picked<<F::Scheme as WorthNamingScheme>::Target>, Error>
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
                Picked::Holder(id) => self.record_row(id.id()),
                Picked::Choose(rows) => {
                    for id in rows {
                        self.record_row(id.id());
                    }
                }
                Picked::Cleared | Picked::Gone | Picked::Withheld => {}
            }
            Ok(result)
        })
    }

    pub(in crate::read) fn lineage<T: worth_query_decl::lowering::EmittedEntity>(
        &self,
        name: worth_value::PersistentNameId,
    ) -> Result<Option<crate::FollowLineage<T>>, Error> {
        self.call.read(|| {
            self.admit(T::ROW_NAME)?;
            let pin = self.snapshot.pinned()?;
            let scheme = pin
                .core
                .lowered
                .typed_scheme::<worth_query_decl::lowering::EmittedNames<T>>()?;
            self.call
                .evidence
                .borrow_mut()
                .observe(pin, RecordedRead::Lineage(name, scheme));
            self.snapshot.lineage(name, scheme)
        })
    }

    fn admit_resolution(&self) -> Result<(), Error> {
        match self.reads.fields {
            Some(_) => Err(self.outside("persistent name")),
            None => Ok(()),
        }
    }

    pub(crate) fn resolve_stored_name(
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

    pub(crate) fn resolve_side<S, D>(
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
