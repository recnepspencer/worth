//! Incremental indexes for deciding which name plans can close at a cut.
use super::{ownership, Error, PoolKey, RowKey, RowSpace, Schema};
use crate::schema::DerivedDecl;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_signal::NodeId;

/// Only recursive ranked groups need to distinguish individual writers
/// while the group is still busy. Index them on the same enter/leave events
/// as the dispatch queues, including disclosure filtering and rank moves.
#[derive(Default)]
pub(in crate::commit) struct Writers {
    nodes: BTreeMap<NodeId, (PoolKey, RowKey)>,
    pub(super) pools: BTreeMap<PoolKey, usize>,
    pub(super) subjects: BTreeSet<RowKey>,
    pub(super) partitions: BTreeMap<(usize, u64), BTreeSet<(u64, NodeId)>>,
    ranks: BTreeMap<NodeId, (usize, u64, u64)>,
}

impl Writers {
    pub(in crate::commit) fn enter(
        &mut self,
        rows: &RowSpace,
        schema: &Schema,
        decl: &DerivedDecl,
        node: NodeId,
        subject: EntityId,
        (rank, partition): (u64, u64),
    ) -> Result<(), Error> {
        if !schema.needs_rank_cuts(decl.group) {
            return Ok(());
        }
        self.partitions
            .entry((decl.group, partition))
            .or_default()
            .insert((rank, node));
        self.ranks.insert(node, (decl.group, partition, rank));
        if !decl.emits.is_empty() {
            let mut owner = subject;
            if let Some(class) = schema.classes().child(subject.table()) {
                rows.scan_while(&crate::rows::out_range(subject, class.via), |key, _| {
                    owner = key.item();
                    Ok(false)
                })?;
            }
            let pool = (decl.output(), owner);
            let writer = ownership(subject, decl.output());
            self.nodes.insert(node, (pool, writer));
            *self.pools.entry(pool).or_default() += 1;
            self.subjects.insert(writer);
        }
        Ok(())
    }

    pub(in crate::commit) fn leave(&mut self, node: NodeId) {
        if let Some((group, partition, rank)) = self.ranks.remove(&node)
            && let Some(set) = self.partitions.get_mut(&(group, partition))
        {
            set.remove(&(rank, node));
        }
        if let Some((pool, writer)) = self.nodes.remove(&node) {
            self.subjects.remove(&writer);
            if let Some(n) = self.pools.get_mut(&pool) {
                *n -= 1;
                if *n == 0 {
                    self.pools.remove(&pool);
                }
            }
        }
    }
}
