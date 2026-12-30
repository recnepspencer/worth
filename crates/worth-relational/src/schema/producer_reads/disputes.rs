//! Alternative authored edges are part of the producer answer, including
//! answers reused from an earlier rehearsal. Reporting never writes an edge.
use crate::derived::ProducerDefect;
use super::{DerivedReads, ProducerStop};
use worth_id::EntityId;

impl DerivedReads<'_, '_> {
    /// Report a choice of direction for a declared authored relation.
    /// Both rows must exist within this producer's read authority.
    pub fn dispute_precedence(
        &mut self,
        kind: u32,
        a: EntityId,
        b: EntityId,
    ) -> Result<(), ProducerStop> {
        let invalid = || ProducerDefect::InvalidEmission.into();
        if self.emission_failed {
            return Err(invalid());
        }
        self.emission_failed = true;
        let relation = self.schema.relation(kind).map_err(|_| invalid())?;
        if a == b
            || a.table() != b.table()
            || relation.from() != a.table()
            || relation.to() != b.table()
            || relation.identified().is_some()
            || relation.symmetric()
            || self.schema.emitted_link(kind)
            || self.schema.emitted(a.table())
            || self.schema.emitted(self.subject.table())
            || !self.exists(a)?
            || !self.exists(b)?
            || self.has_edge(a, kind, b)?
            || self.has_edge(b, kind, a)?
        {
            return Err(invalid());
        }
        // Deduplicate reports even when a scan visits the pair both ways.
        self.emitted.disputes.insert((kind, (a.min(b), a.max(b))));
        self.emission_failed = false;
        Ok(())
    }
}
