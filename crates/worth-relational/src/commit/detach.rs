//! A detach exemption is directional. It needs both a removed link and
//! a deleted endpoint in the same transition. An undo restoring the link,
//! an explicit rename or a transfer to another edge never qualifies.

use super::tx_graph::EdgeOrigin;
use super::Tx;
use crate::naming::{is_lineage_row, LineageOp, NameHolder, Record};
use crate::rows::{directory_key, Cell, Draft, Edge, RowKey, RowRead, RowSpace};
use crate::schema::Schema;
use crate::Error;
use worth_value::DeleteRule;

pub enum Destination<'a> {
    Snapshot(&'a RowSpace),
    Candidate(&'a Draft),
}

impl Destination<'_> {
    fn row(&self, key: &RowKey) -> Result<Option<Cell>, Error> {
        match self {
            Self::Snapshot(rows) => rows.row(key),
            Self::Candidate(rows) => rows.peek(key),
        }
    }

    /// Which removed edge, if any, accounts for the entire change to
    /// this half, its name index or the name's lineage record.
    pub fn detached(
        &self,
        schema: &Schema,
        before: &RowSpace,
        key: &RowKey,
    ) -> Result<Option<Edge>, Error> {
        let edge = if is_lineage_row(key) {
            let (Some(old), Some(new)) = (before.get(key)?, self.row(key)?) else {
                return Ok(None);
            };
            let mut prior = Record::decode(old.cell())?;
            let NameHolder::Relation(holder) = prior.state.holder() else {
                return Ok(None);
            };
            if !prior.state.is_live() {
                return Ok(None);
            }
            let next = Record::decode(&new)?;
            prior.retire(LineageOp::Retire, next.retired);
            if prior != next {
                return Ok(None);
            }
            Edge::from(holder)
        } else if let Some(edge) = Edge::from_row_or_name(key) {
            if self.row(key)?.is_some() {
                return Ok(None);
            }
            edge
        } else {
            return Ok(None);
        };
        let Ok(decl) = schema.relation(edge.kind) else {
            return Ok(None);
        };
        if decl.required_target_ability().is_none() {
            return Ok(None);
        }
        let removed = |key: RowKey| -> Result<bool, Error> {
            Ok(before.get(&key)?.is_some() && self.row(&key)?.is_none())
        };
        let [forward, _] = edge.keys();
        let cleanup = removed(forward)?
            && ((decl.on_delete() == DeleteRule::Detach && removed(directory_key(edge.to))?)
                || (!decl.owned() && removed(directory_key(edge.from))?));
        Ok(cleanup.then_some(edge))
    }
}

impl Tx {
    /// A merged edge may precede its emitted endpoint. Only the settled
    /// image decides absence. Re-evaluate readers if cleanup changed it.
    pub(super) fn detach_unplaced(&mut self) -> Result<bool, Error> {
        if self.imported.source.is_none() {
            return Ok(false);
        }
        let mut dropped = false;
        for key in self.rows.written() {
            let Some(edge) = Edge::from_out_row(&key) else {
                continue;
            };
            if self.schema.emitted_link(edge.kind) || !self.rows.contains(&key)? {
                continue;
            }
            for id in [edge.from, edge.to] {
                if self.schema.emitted(id.table())
                    && !self.rows.contains(&directory_key(id))?
                    && let Ok(decl) = self.schema.relation(edge.kind)
                    && decl.identified().is_none()
                    && decl.on_delete() == DeleteRule::Detach
                {
                    self.drop_edge(edge)?;
                    dropped = true;
                    break;
                }
            }
        }
        Ok(dropped)
    }

    /// A replay has no erase call. Recover cleanup from the settled net
    /// change, before any caller note can author a link or transfer a name.
    pub fn note_detachments(&mut self, writes: &[(RowKey, Option<Cell>)]) -> Result<(), Error> {
        if self.actor.is_none() {
            return Ok(());
        }
        let destination = Destination::Candidate(&self.rows);
        for (key, after) in writes {
            if after.is_none()
                && Edge::from_row(key).is_some()
                && let Some(edge) = destination.detached(&self.schema, self.rows.base(), key)?
            {
                for half in edge.keys() {
                    self.edges.entry(half).or_insert(EdgeOrigin::Cleanup);
                }
            }
        }
        Ok(())
    }

    pub(super) fn cleanup_only(&self, key: &RowKey) -> Result<bool, Error> {
        if self.edges.is_empty() {
            return Ok(false);
        }
        let destination = Destination::Candidate(&self.rows);
        let edge = destination.detached(&self.schema, self.rows.base(), key)?;
        Ok(edge.is_some_and(|edge| {
            edge.keys()
                .iter()
                .all(|half| self.edges.get(half) == Some(&EdgeOrigin::Cleanup))
        }))
    }
}
