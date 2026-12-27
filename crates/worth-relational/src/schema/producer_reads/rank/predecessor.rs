//! A dependent points to its inputs. Read one edge, including its absence.
use super::{DerivedReads, IndexQuery, Position, ProbeRows, Unproduced};
use worth_id::{EntityId, SchemaAspectId};

impl DerivedReads<'_, '_> {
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
