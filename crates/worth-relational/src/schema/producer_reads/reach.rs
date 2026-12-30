//! Only the structural rank comparison may inspect a candidate beyond
//! the target. No point read of a later producer or its payload is made.
use super::{DerivedReads, ProducerFailure, Unproduced};
use crate::rows::{aspect_key, named, out_key, RowKey};
use crate::schema::{EdgeDirection, TopologicalRank};
use crate::TraversalLimit;
use std::ops::RangeInclusive;
use worth_id::EntityId;
use worth_value::Value;

impl<'r> DerivedReads<'r, '_> {
    pub(crate) fn incomplete(&mut self, name: &'static str, limit: TraversalLimit) -> Unproduced {
        self.failure
            .get_or_insert(ProducerFailure::ReachIncomplete(name, limit));
        Unproduced::refused("precedence traversal incomplete")
    }

    pub(crate) fn reach_schema(&self) -> &'r crate::Schema {
        self.schema
    }

    pub(crate) fn reach_owner(
        &mut self,
        rule: &TopologicalRank,
    ) -> Result<Option<EntityId>, Unproduced> {
        self.admit_fields(rule.field)?;
        self.subject_discloser()
    }

    pub(crate) fn scan_precedence(
        &mut self,
        range: &RangeInclusive<RowKey>,
        rule: &TopologicalRank,
        owner: EntityId,
        mut visit: impl FnMut(EntityId, Option<u64>) -> bool,
    ) -> Result<(), Unproduced> {
        let anchor = range.start();
        self.check_link_order(
            anchor.aspect().get(),
            EdgeDirection::Out,
            Some(anchor.entity()),
        )?;
        // Settlement verifies that all members share this placement.
        let at = self
            .placement(owner)?
            .ok_or_else(|| Unproduced::refused("missing precedence owner"))?;
        let source = self.source;
        let classes = self.schema.classes();
        let scanned = self.reads.scan_authored_while(
            source,
            range.start()..=range.end(),
            |reads, key, half| {
                let mut cell = |at: RowKey| {
                    Ok(reads
                        .row(source, &at)?
                        .and_then(|row| row.cell_of(at.aspect()).cloned()))
                };
                let id = key.item();
                // Independent edge rows must themselves share disclosure.
                let edge = half.cell_of(key.aspect()).and_then(named);
                for row in [Some(id), edge].into_iter().flatten() {
                    let Some(class) = classes.child(row.table()) else {
                        return Ok(true);
                    };
                    if class.owner != owner.table()
                        || cell(out_key(row, class.via, owner))?.is_none()
                    {
                        return Ok(true);
                    }
                }
                if cell(out_key(id, rule.owner, owner))?.is_none() {
                    return Ok(true);
                }
                let rank = match cell(aspect_key(at, id, rule.field))?
                    .as_ref()
                    .and_then(|c| c.inline())
                {
                    Some([Value::UInt(n)]) => Some(*n),
                    _ => None,
                };
                Ok(visit(id, rank))
            },
        );
        self.record(scanned)
    }
}
