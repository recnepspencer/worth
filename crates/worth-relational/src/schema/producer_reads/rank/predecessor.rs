//! What a ranked reader sees of the ranks before it: the whole prefix, or one
//! edge to an input, including its absence.
use super::{DerivedReads, IndexQuery, Position, ProbeRows, Unproduced};
use crate::rows::RowKey;
use worth_id::{EntityId, SchemaAspectId};

impl DerivedReads<'_, '_> {
    /// Read the strict prefix, including gaps before, between and after
    /// the returned subjects. Rank zero has no possible predecessor.
    pub fn earlier(&mut self) -> Result<Vec<EntityId>, Unproduced> {
        let Some(Position::Ranked { rank, .. }) = self.position else {
            return Err(Unproduced::refused("earlier requires a ranked producer"));
        };
        let Some(last) = rank.checked_sub(1) else {
            return Ok(Vec::new());
        };
        let cluster = self
            .placement(self.subject)?
            .ok_or_else(|| Unproduced::refused("missing ranked subject"))?
            .cluster;
        if !self.admit_cluster(cluster)? {
            return Ok(Vec::new());
        }
        let field = self
            .schema
            .rank_field(self.subject.table())
            .ok_or_else(|| Unproduced::refused("missing rank projection"))?;
        self.admit_fields(field)?;
        let key = |at| RowKey::rank_key(cluster, self.subject.table(), field, at);
        let mut ids = Vec::new();
        let count = self.scan_keys(&(key(0)..=*key(last).items_range().end()), |_, row| {
            ids.extend(crate::rows::named(row));
        })?;
        if worth_id::usize_to_u64(ids.len()) != count {
            return Err(Unproduced::refused("invalid rank projection"));
        }
        Ok(ids)
    }

    pub(super) fn reader_root(&mut self) -> Result<EntityId, Unproduced> {
        if !self.schema.emitted(self.subject.table()) {
            return self.authored_root(self.subject);
        }
        self.inherited_rank(self.subject)?
            .map(|r| r.root)
            .ok_or_else(|| self.out_of_order())
    }

    pub(crate) fn predecessor(&mut self, kind: u32, id: EntityId) -> Result<bool, Unproduced> {
        let Some(position @ Position::Ranked { .. }) = self.position else {
            return Err(self.out_of_order());
        };
        let subject = self.reader_root()?;
        if !self.schema.relation(kind).is_ok_and(|r| {
            r.acyclic()
                && r.identified().is_none()
                && r.from() == subject.table()
                && r.to() == id.table()
        }) || self.schema.link_emitter(kind).is_some()
        {
            return Err(self.refuse_standing("expected an authored acyclic dependency"));
        }
        if !self.disclosed_with_subject(id)? || !self.has_edge(subject, kind, id)? {
            return Ok(false);
        }
        self.admit_table_order(id.table())?;
        let Some(at) = self.placement(id)? else {
            return Ok(false);
        };
        // Using the reader's own phase prohibits even an equal-rank peer.
        self.check_rank(id, at, Some(position.phase()))?;
        Ok(true)
    }

    /// Restrict the earlier prefix to the emissions of one direct predecessor.
    pub fn probe_predecessor(
        &mut self,
        kind: u32,
        id: EntityId,
        aspect: SchemaAspectId,
        query: IndexQuery,
    ) -> Result<Vec<EntityId>, Unproduced> {
        let mut ids = Vec::new();
        if self.predecessor(kind, id)? {
            let owner = self.subject_scope()?;
            let hits = ProbeRows::All(&mut ids, Some(id));
            self.read_partition(owner, aspect, query, hits, true)?;
        }
        Ok(ids)
    }
}
