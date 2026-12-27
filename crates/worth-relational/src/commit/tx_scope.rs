//! Where a transaction stands: the clock its commit takes, the head it
//! began on and the disclosure scope of one entity.

use worth_id::{EntityId, ScopeKey};

use super::authorized::{admit_scope_write, admit_writes, CommittedRowRef};
use super::{Advance, Tx};
use crate::constraints::{move_claims, sync_isolated_refs, sync_noncanonical};
use crate::rows::{
    aspect_key, cluster_of, directory_key, locate, require, DirectoryRow, RowKey, StoredCell,
    PRESENCE,
};
use crate::Error;

impl Tx {
    /// The branch clock the commit takes when it lands on the head this
    /// transaction began on; a commit replayed onto a moved head takes a
    /// later one. A merge takes one past its source's clock too.
    pub fn commit_clock(&self) -> Result<u64, Error> {
        self.base
            .next_clock(&self.reference, self.advancing.merge_source)
    }

    /// The head this transaction began on.
    pub fn base_head(&self) -> worth_id::CommitId {
        self.reference.head
    }

    /// The disclosure scope `entity` is placed in as this action sees it;
    /// `None` when it does not exist on the branch.
    pub fn scope_of(&mut self, entity: EntityId) -> Result<Option<ScopeKey>, Error> {
        Ok(locate(&mut self.rows, entity)?.map(|placement| placement.scope))
    }

    /// Moves a placed entity and its co-disclosed children to `scope`.
    /// A class keeps its identity-derived cluster. Other rows follow
    /// the destination scope's cluster. Edges and identities survive.
    pub fn move_scope(&mut self, entity: EntityId, scope: ScopeKey) -> Result<(), Error> {
        self.schema.require_authored(entity.table())?;
        if self.schema.authored_witnesses(entity.table()) || scope == ScopeKey::WITNESSED {
            return Err(Error::Schema("witnessed placement is immutable"));
        }
        let old = require(&mut self.rows, entity)?;
        self.admit_move(entity, old.scope, scope)?;
        let members = self.move_members(entity, old.scope != scope)?;
        if old.scope == scope {
            return self.rows.place(entity, Some(old), old);
        }
        let cluster = if self.schema.in_disclosure_class(entity.table()) {
            old.cluster
        } else {
            cluster_of(scope)
        };
        let new = DirectoryRow { cluster, scope };
        // Stage the entire class together. A caller may handle a claim
        // refusal and continue writing in the same transaction.
        self.rows.try_write(|rows| {
            let (mut released, mut taken) = (Vec::new(), Vec::new());
            for member in members {
                rows.place(member, Some(old), new)?;
                sync_noncanonical(&self.schema, rows, member, Some(old), Some(new))?;
                if self.schema.emitted(member.table())
                    || (old.cluster == cluster && self.schema.unique().is_empty())
                {
                    continue;
                }
                for (key, cell) in rows.entity_rows(member, old)? {
                    let aspect = key.aspect();
                    if old.cluster != cluster {
                        rows.delete(key)?;
                    }
                    if aspect == PRESENCE {
                        continue;
                    }
                    released.push((member, old, aspect, Some(cell.clone())));
                    if old.cluster != cluster {
                        // Settlement declares each output at its new placement.
                        if self.schema.produces(aspect) {
                            sync_isolated_refs(
                                &self.schema,
                                rows,
                                member,
                                aspect,
                                (Some(&cell), None),
                            )?;
                            continue;
                        }
                        rows.put(aspect_key(new, member, aspect), cell.clone())?;
                    }
                    taken.push((member, new, aspect, Some(cell)));
                }
            }
            move_claims(&self.schema, rows, (&released, &taken), None)
        })
    }

    /// A direct move and an adopted move both read the original placement
    /// on this transaction's head. The destination only requires write.
    /// The action's own birth has no committed identity to judge: both
    /// scopes are judged as a scope write, before any claim is probed.
    fn admit_move(&mut self, entity: EntityId, from: ScopeKey, to: ScopeKey) -> Result<(), Error> {
        let committed = CommittedRowRef::committed(&mut self.rows, entity)?;
        if self.authority.disclosure_audience().is_some()
            && committed.is_some()
            && !self.field_reader()?.visible(entity)?
        {
            return Err(Error::UnknownEntity(entity));
        }
        let Some(actor) = self.authority.write_actor() else {
            return Ok(());
        };
        match committed {
            Some(row) => {
                let rows = [from, to].map(|scope| row.in_scope(scope));
                admit_writes(self, actor, &rows, &[])
            }
            None => [from, to]
                .into_iter()
                .try_for_each(|scope| admit_scope_write(self, actor, scope)),
        }
    }

    /// Check adopted moves before probing claims. For every merge, retire
    /// outputs at departed keys so settlement can derive them at the new ones.
    pub fn prepare_merged_placements(
        &mut self,
        writes: &[(RowKey, Option<StoredCell>)],
    ) -> Result<(), Error> {
        for (key, after) in writes {
            if *key != directory_key(key.entity()) {
                continue;
            }
            let (Some(before), Some(after)) = (self.rows.get_committed(key)?, after) else {
                continue;
            };
            let old = DirectoryRow::decode(&before)?;
            let new = DirectoryRow::decode(after)?;
            if self.advancing.advance == Advance::GestureAdopt && old.scope != new.scope {
                self.admit_move(key.entity(), old.scope, new.scope)?;
            }
            // Generated placement keys were stripped from the three-way
            // inputs. Stage them before seal accounts for name refreshes.
            if old.scope != new.scope && self.schema.disclosure_owner_table(key.entity().table()) {
                for id in self.move_members(key.entity(), true)? {
                    if self.schema.emitted(id.table()) {
                        self.rows.place(id, Some(old), new)?;
                    }
                }
            }
            if old.cluster != new.cluster {
                for (_, decl) in self.schema.derived_for_table(key.entity().table()) {
                    let output = aspect_key(old, key.entity(), decl.output);
                    if let Some(prior) = self.rows.get(&output)? {
                        sync_isolated_refs(
                            &self.schema,
                            &mut self.rows,
                            key.entity(),
                            decl.output,
                            (Some(&prior), None),
                        )?;
                        self.rows.delete(output)?;
                    }
                }
            }
        }
        Ok(())
    }
}
