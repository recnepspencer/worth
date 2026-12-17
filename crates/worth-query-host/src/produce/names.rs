//! Persistent names inside a producer, read exactly as a pinned snapshot
//! reads them and confined as every other producer read is: a holder
//! not disclosed with the subject reads like a name never born. Each
//! holder-index row and lineage record a lookup or resolution consults is
//! a tracked dependency, so the producer re-runs when that name is born,
//! split, merged or retired, and for no naming write elsewhere.

use worth_id::EntityId;
use worth_query_decl::{SplitsWith, WorthEntity, WorthNameDiscriminator, WorthNameRole};
use worth_relational::{EntityName, NameSelection, ResolvedName, Unproduced};

use super::reads::ProducerReads;

impl ProducerReads<'_, '_, '_> {
    /// The live persistent name `entity` holds, if it is a row of an
    /// entity the producer reads, disclosed with the subject and named.
    pub fn name_of(&mut self, entity: EntityId) -> Result<Option<EntityName>, Unproduced> {
        self.admit_named(entity)?;
        self.reads.name_of(entity)
    }

    /// What `name` names now, through splits, merges and retirement. Every
    /// holder it answers is a row of an entity the producer reads.
    pub fn resolve_name(
        &mut self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Unproduced> {
        let resolved = self.reads.resolve(name, selection)?;
        let holders = match &resolved {
            ResolvedName::Exact(holder) => std::slice::from_ref(holder),
            ResolvedName::Plural(holders)
            | ResolvedName::Ambiguous {
                candidates: holders,
            } => holders,
            ResolvedName::Retired { .. } => &[],
        };
        for &holder in holders {
            self.admit_named(holder)?;
        }
        Ok(resolved)
    }

    /// Select a direct child by its role and complete typed label, then
    /// resolve only that child's lineage. The scheme must be one the
    /// program declares, naming an entity the producer reads.
    pub fn resolve_side<S, D>(
        &mut self,
        name: EntityName,
        role: S::Role,
        side: &D,
    ) -> Result<ResolvedName<EntityId>, Unproduced>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
    {
        let scheme = crate::schema::admit_scheme::<S>(&self.inputs.schemes)
            .ok()
            .filter(|_| self.declares::<S::Target>())
            .ok_or_else(|| {
                Unproduced::refused(format!(
                    "producer `{}` resolved a side of naming scheme `{}`, which it does not declare for an entity it reads",
                    self.producer,
                    S::SCHEME.name()
                ))
            })?;
        let label = self.reads.split_label(scheme, role.tag(), side)?;
        self.resolve_name(name, NameSelection::TypedSide(&label))
    }

    /// Refuses a name holder of an entity the producer's `reads` does not
    /// declare: the producer reads names only of rows it may read.
    fn admit_named(&self, holder: EntityId) -> Result<(), Unproduced> {
        if self.inputs.declared.contains_key(&holder.table()) {
            return Ok(());
        }
        Err(Unproduced::refused(format!(
            "producer `{}` read the name of a row whose entity its `reads` does not declare",
            self.producer
        )))
    }
}
