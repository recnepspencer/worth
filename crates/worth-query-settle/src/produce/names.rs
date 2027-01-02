//! Persistent names inside a producer, read exactly as a pinned snapshot
//! reads them and confined as every other producer read is: a holder
//! not disclosed with the subject reads like a name never born. Each
//! holder-index row and lineage record a lookup or resolution consults is
//! a tracked dependency, so the producer re-runs when that name is born,
//! split, merged or retired, and for no naming write elsewhere.

use worth_id::{EntityId, TableId};
use worth_query_decl::lowering::SplitsWith;
use worth_query_decl::lowering::{WorthEntity, WorthNameDiscriminator, WorthNameRole};
use worth_relational::{EntityName, NameSelection, ProducerDefect, ProducerStop, ResolvedName};

use super::reads::Evaluation;
use worth_query_decl::lowering::WorthNamingScheme;

impl Evaluation<'_, '_, '_> {
    pub(super) fn followed<E, F, I>(
        &mut self,
        row: worth_query_decl::EntityRef<E>,
        field: worth_query_decl::lowering::FieldRef<E, F, I>,
    ) -> Result<F::Observation, ProducerStop>
    where
        E: worth_query_decl::lowering::Follows<I>,
        F: worth_query_decl::lowering::FollowField,
    {
        use super::refusal::codec;
        use worth_query_decl::{lowering::FieldType, EntityRef, Followed, NameStanding};
        let layout = self.layout(row)?;
        let denied = |_| ProducerDefect::Undeclared;
        let source = layout
            .fields()
            .get(field.index())
            .ok_or(ProducerDefect::Undeclared)?;
        let (standing, _, within) = source.pick().ok_or(ProducerDefect::Undeclared)?;
        let scheme =
            crate::schema::admit_scheme::<F::Scheme>(&self.inputs.schemes).map_err(denied)?;
        let link = if let Some(via) = within {
            let released = self
                .inputs
                .projections
                .get(&field.id())
                .ok_or(ProducerDefect::Undeclared)?;
            Some((row.id(), layout.aspect_of(via).map_err(denied)?, *released))
        } else {
            None
        };
        let mut reads = self.reads.borrow_mut();
        let cell = reads.get(row.id(), layout.aspect_of(field.index()).map_err(denied)?)?;
        let Some([worth_value::Value::Name(name)]) = cell.as_deref() else {
            // A clear tombstone and a never-written slot are both empty.
            // A missing referencing row is still a producer defect.
            if F::SHAPE.is_optional()
                && cell.as_deref().is_none_or(<[_]>::is_empty)
                && (row.id() == self.subject || reads.exists(row.id())?)
            {
                return Ok(F::EMPTY);
            }
            return Err(ProducerDefect::MissingRow.into());
        };
        let state = reads.output(row.id(), layout.aspect_of(standing).map_err(denied)?)?;
        let Some([value]) = state.as_deref() else {
            return Ok(Followed::Withheld.into());
        };
        let state = NameStanding::from_value(value).map_err(codec)?;
        let found = reads.resolve_complete(**name, scheme, link)?;
        let observation = match (state, found) {
            (NameStanding::Live, Some(ResolvedName::Exact(id))) => {
                Followed::Live(EntityRef::new(id).map_err(codec)?)
            }
            (NameStanding::Choose, Some(ResolvedName::Ambiguous { candidates }))
                if candidates.len() >= 2 =>
            {
                let mut candidates = candidates
                    .into_iter()
                    .map(EntityRef::new)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(codec)?;
                candidates.sort_unstable();
                Followed::Broken { candidates }
            }
            (NameStanding::Retired, Some(ResolvedName::Retired { .. })) => Followed::Retired,
            _ => Followed::Withheld,
        };
        Ok(observation.into())
    }

    /// The live persistent name `entity` holds, if it is a row of an
    /// entity the producer reads, disclosed with the subject and named.
    pub(super) fn name_of<S: WorthNamingScheme>(
        &mut self,
        entity: EntityId,
    ) -> Result<Option<EntityName>, ProducerStop> {
        let declared = entity.table() == TableId::derive(S::SCHEME.entity())
            && self.inputs.declared.contains_key(&entity.table());
        admitted(declared)?;
        self.reads.borrow_mut().name_of(entity)
    }

    /// What `name` names now, through splits, merges and retirement. Every
    /// holder it reaches, live or retired, is a row of an entity the
    /// producer reads: an undeclared one refuses before any of its rows is
    /// read, so a caught refusal depends on nothing of that holder.
    pub(super) fn resolve_name<S: WorthNamingScheme>(
        &mut self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, ProducerStop> {
        self.resolve_stored_name::<S>(name.id().to_bytes(), selection)
    }

    /// Verify a stored entity name and follow its disclosed lineage under
    /// the same read restrictions as [`Self::resolve_name`]. A withheld
    /// root is tracked and refused exactly like an absent one.
    pub(super) fn resolve_stored_name<S: WorthNamingScheme>(
        &mut self,
        bytes: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, ProducerStop> {
        let name = worth_value::PersistentNameId::from_bytes(bytes);
        let declared = &self.inputs.declared;
        let admit = |table: TableId| {
            admitted(table == TableId::derive(S::SCHEME.entity()) && declared.contains_key(&table))
        };
        self.reads
            .borrow_mut()
            .resolve_admitting::<worth_relational::OfEntity>(name, selection, &admit)
    }

    /// Select a direct child by its role and complete typed label, then
    /// resolve only that child's lineage. The scheme must be one the
    /// program declares, naming an entity the producer reads.
    pub(super) fn resolve_side<S, D>(
        &mut self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, ProducerStop>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
    {
        let scheme = crate::schema::admit_scheme::<S>(&self.inputs.schemes)
            .ok()
            .filter(|_| self.declares::<S::Target>())
            .ok_or(ProducerDefect::Undeclared)?;
        let label = self
            .reads
            .borrow_mut()
            .split_label(scheme, role.tag(), side)?;
        self.resolve_name::<S>(name, NameSelection::TypedSide(&label))
    }
}

/// A producer reads names only of rows whose entity it may read.
fn admitted(declared: bool) -> Result<(), ProducerDefect> {
    declared.then_some(()).ok_or(ProducerDefect::Undeclared)
}
