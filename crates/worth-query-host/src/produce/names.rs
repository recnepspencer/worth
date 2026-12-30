//! Persistent names inside a producer, read exactly as a pinned snapshot
//! reads them and confined as every other producer read is: a holder
//! not disclosed with the subject reads like a name never born. Each
//! holder-index row and lineage record a lookup or resolution consults is
//! a tracked dependency, so the producer re-runs when that name is born,
//! split, merged or retired, and for no naming write elsewhere.

use worth_id::{EntityId, TableId};
use worth_query_decl::{SplitsWith, WorthEntity, WorthNameDiscriminator, WorthNameRole};
use worth_relational::{EntityName, NameSelection, ResolvedName, Unproduced};

use super::reads::Evaluation;
use worth_query_decl::WorthNamingScheme;

impl Evaluation<'_, '_, '_> {
    /// The live persistent name `entity` holds, if it is a row of an
    /// entity the producer reads, disclosed with the subject and named.
    pub(super) fn name_of<S: WorthNamingScheme>(
        &mut self,
        entity: EntityId,
    ) -> Result<Option<EntityName>, Unproduced> {
        let declared = entity.table() == TableId::derive(S::SCHEME.entity())
            && self.inputs.declared.contains_key(&entity.table());
        admitted(declared, self.producer)?;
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
    ) -> Result<ResolvedName<EntityId>, Unproduced> {
        self.resolve_stored_name::<S>(name.id().to_bytes(), selection)
    }

    /// Verify a stored entity name and follow its disclosed lineage under
    /// the same read restrictions as [`Self::resolve_name`]. A withheld
    /// root is tracked and refused exactly like an absent one.
    pub(super) fn resolve_stored_name<S: WorthNamingScheme>(
        &mut self,
        bytes: [u8; 32],
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<EntityId>, Unproduced> {
        let name = worth_value::PersistentNameId::from_bytes(bytes);
        let (declared, producer) = (&self.inputs.declared, self.producer);
        let admit = |table: TableId| {
            admitted(
                table == TableId::derive(S::SCHEME.entity()) && declared.contains_key(&table),
                producer,
            )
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
        let label = self
            .reads
            .borrow_mut()
            .split_label(scheme, role.tag(), side)?;
        self.resolve_name::<S>(name, NameSelection::TypedSide(&label))
    }
}

/// A producer reads names only of rows whose entity it may read.
fn admitted(declared: bool, producer: &str) -> Result<(), Unproduced> {
    if declared {
        return Ok(());
    }
    Err(Unproduced::refused(format!(
        "producer `{producer}` read the name of a row whose entity its `reads` does not declare"
    )))
}
