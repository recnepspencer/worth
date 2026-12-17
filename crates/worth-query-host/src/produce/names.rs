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
    /// The live persistent name `entity` holds, if it is disclosed with
    /// the subject and named.
    pub fn name_of(&mut self, entity: EntityId) -> Result<Option<EntityName>, Unproduced> {
        self.reads.name_of(entity)
    }

    /// What `name` names now, through splits, merges and retirement.
    pub fn resolve_name(
        &mut self,
        name: EntityName,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Unproduced> {
        self.reads.resolve(name, selection)
    }

    /// Select a direct child by its role and complete typed label, then
    /// resolve only that child's lineage. The scheme must be one the
    /// program declares, for its declared target entity.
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
        let declared = self.inputs.naming.contains(&S::SCHEME)
            && (self.inputs.declared.values()).any(|e| *e == <S::Target as WorthEntity>::ENTITY);
        let scheme = (self.inputs.schemes.get(S::SCHEME.name()))
            .filter(|_| declared)
            .ok_or_else(|| {
                Unproduced::refused(format!(
                    "producer `{}` resolved a side of naming scheme `{}`, which it does not declare for an entity it reads",
                    self.producer,
                    S::SCHEME.name()
                ))
            })?;
        let label = self.reads.split_label(*scheme, role.tag(), side)?;
        self.resolve_name(name, NameSelection::TypedSide(&label))
    }
}
