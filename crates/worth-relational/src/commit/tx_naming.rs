//! A transaction's persistent-naming operations: batches in verified mint
//! order, named entity creation under the three-way re-minting law, and
//! group naming. Every operation reads and writes branch rows through the
//! tracked draft, so the fence re-proves what it relied on, and records
//! the lineage posture the commit settles.

use worth_id::{EntityId, ScopeKey, TableId};

use super::tx::Tx;
use crate::naming::{
    birth, Birth, EntityName, GroupName, GroupPart, Lineage, NameHolder, NameKind, NameSpec,
    NameState, Naming, NamingBatch, OfEntity, PersistentName,
};
use crate::Error;

impl Tx {
    pub(super) fn naming(&mut self) -> Naming<'_> {
        Naming {
            schema: &self.schema,
            rows: &mut self.rows,
            clock: self.reference.clock + 1,
            checks: &mut self.postures,
        }
    }

    /// Applies a naming batch in its verified mint order; answers each
    /// operation's output names.
    pub fn name<K: NameKind>(
        &mut self,
        batch: &NamingBatch<K>,
    ) -> Result<Vec<Vec<PersistentName<K>>>, Error> {
        let outputs = batch.apply(&mut self.naming())?;
        Ok(outputs
            .into_iter()
            .map(|names| names.into_iter().map(PersistentName::minted).collect())
            .collect())
    }

    /// The lineage of `name` on this branch as this action sees it.
    pub fn lineage<K: NameKind>(&mut self, name: PersistentName<K>) -> Result<Lineage<K>, Error> {
        let record = self.naming().record(name.id())?;
        if record.kind != K::TAG {
            return Err(Error::UnknownName(name.id()));
        }
        Ok(Lineage::new(record))
    }

    /// Creates an entity of `table` named by `spec`. A name retired by an
    /// earlier commit comes back on the exact entity id it recorded, so
    /// every reference to that id holds again; a name retired earlier in
    /// this commit continues on a new entity; a live name refuses as
    /// [`Error::DuplicateBirth`].
    pub fn create_named(
        &mut self,
        table: TableId,
        cluster: u64,
        scope: ScopeKey,
        spec: &NameSpec,
    ) -> Result<(EntityId, EntityName, Birth), Error> {
        let restored = self.retired_holder(spec)?;
        let entity = match restored {
            Some(entity) if entity.table() == table => {
                self.insert(entity, cluster, scope)?;
                entity
            }
            Some(_) => return Err(Error::Naming("a restored name keeps its table")),
            None => self.create(table, cluster, scope)?,
        };
        let (name, birth) = self.name_entity(entity, spec)?;
        Ok((entity, name, birth))
    }

    /// Names an existing entity by `spec`.
    pub fn name_entity(
        &mut self,
        entity: EntityId,
        spec: &NameSpec,
    ) -> Result<(EntityName, Birth), Error> {
        let mut naming = self.naming();
        let name = birth(&mut naming, OfEntity::TAG, spec, NameHolder::Entity(entity))?;
        let record = naming.record(name)?;
        let born = match record.op {
            crate::naming::LineageOp::Restore => Birth::Restored,
            crate::naming::LineageOp::Preserve => Birth::Preserved,
            crate::naming::LineageOp::Create
            | crate::naming::LineageOp::Split
            | crate::naming::LineageOp::Merge
            | crate::naming::LineageOp::Retire => Birth::Fresh,
        };
        Ok((PersistentName::minted(name), born))
    }

    /// The entity a name `spec` mints recorded, when an earlier commit
    /// retired it: the id a re-creation restores.
    fn retired_holder(&mut self, spec: &NameSpec) -> Result<Option<EntityId>, Error> {
        let name = Naming::born(
            &crate::naming::grammar_of(OfEntity::TAG, spec),
            NameHolder::Group,
        )
        .name;
        let committed = self.rows.get_committed(&crate::naming::lineage_key(name))?;
        Ok(match committed {
            Some(cell) => {
                let record = crate::naming::Record::decode(&cell)?;
                let current = self.naming().record(name)?;
                match (record.state, current.state.is_live()) {
                    (
                        NameState::Retired {
                            last_holder: NameHolder::Entity(entity),
                        },
                        false,
                    ) => Some(entity),
                    _ => None,
                }
            }
            None => None,
        })
    }

    /// Births the group `spec` names over `members`.
    pub fn name_group(
        &mut self,
        spec: &NameSpec,
        members: &[EntityName],
    ) -> Result<(GroupName, Birth), Error> {
        let (name, birth) = self.naming().name_group(spec, members)?;
        Ok((PersistentName::minted(name), birth))
    }

    /// Regroups the members of `groups` into `parts`; answers each part's
    /// group, continuing old identities as each group's scheme rules.
    pub fn regroup(
        &mut self,
        groups: &[GroupName],
        parts: &[GroupPart],
    ) -> Result<Vec<GroupName>, Error> {
        let groups: Vec<_> = groups.iter().map(|group| group.id()).collect();
        let names = self.naming().regroup(&groups, parts)?;
        Ok(names.into_iter().map(PersistentName::minted).collect())
    }

    /// Retires a group; a later birth of the same inputs revives it.
    pub fn dissolve_group(&mut self, group: GroupName) -> Result<(), Error> {
        self.naming().dissolve_group(group.id())
    }
}
