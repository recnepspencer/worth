//! Only the structural rank comparison may inspect a candidate beyond
//! the target. No point read of a later producer or its payload is made.
use super::{DerivedReads, Fault, ProducerStop};
use crate::rows::{aspect_key, out_key, RowKey};
use crate::schema::ProducerDefect;
use crate::schema::{EdgeDirection, TopologicalRank};
use crate::TraversalLimit;
use std::ops::RangeInclusive;
use worth_id::EntityId;
use worth_value::Value;

impl<'r> DerivedReads<'r, '_> {
    pub(crate) fn incomplete(&mut self, name: &'static str, limit: TraversalLimit) -> ProducerStop {
        self.fail(Fault::ReachIncomplete(name, limit))
    }

    pub(crate) fn reach_schema(&self) -> &'r crate::Schema {
        self.schema
    }

    pub(crate) fn reach_owner(
        &mut self,
        rule: &TopologicalRank,
    ) -> Result<Option<EntityId>, ProducerStop> {
        self.admit_fields(rule.field)?;
        self.subject_discloser()
    }

    pub(crate) fn scan_precedence(
        &mut self,
        range: &RangeInclusive<RowKey>,
        rule: &TopologicalRank,
        owner: EntityId,
        mut visit: impl FnMut(EntityId, Option<u64>) -> bool,
    ) -> Result<(), ProducerStop> {
        let anchor = range.start();
        self.check_link_order(
            anchor.aspect().get(),
            EdgeDirection::Out,
            Some(anchor.entity()),
        )?;
        // Settlement verifies that all members share this placement.
        let at = self
            .placement(owner)?
            .ok_or_else(|| self.defect(ProducerDefect::MissingRow))?;
        let source = self.source;
        let classes = self.schema.classes();
        let mut foreign = false;
        let scanned =
            self.reads
                .scan_authored_while(source, range.start()..=range.end(), |reads, key, _| {
                    let mut cell = |at: RowKey| {
                        Ok(reads
                            .row(source, &at)?
                            .and_then(|row| row.cell_of(at.aspect()).cloned()))
                    };
                    let id = key.item();
                    let disclosed = match classes.child(id.table()) {
                        Some(class) if class.owner == owner.table() => {
                            cell(out_key(id, class.via, owner))?.is_some()
                        }
                        _ => false,
                    };
                    if !disclosed {
                        foreign = crate::kernel::outside_class(
                            cell(crate::rows::directory_key(id))?.is_some(),
                            disclosed,
                        );
                        return Ok(!foreign);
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
                });
        self.record(scanned)?;
        if foreign {
            return Err(self.defect(ProducerDefect::OutsideClass));
        }
        Ok(())
    }
}
