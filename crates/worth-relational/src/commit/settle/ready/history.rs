//! A historical graph settles privately against immutable rows. Only newly
//! declared children enter after seeding. No publication, speculation or
//! movement of an emitted row is possible here.
use super::{DerivedReport, DerivedState, Error, IndexSet, OrderedReady, RowSpace, Schema, Work};
use crate::schema::Parents;
use worth_id::{CommitSeq, Stamp};

impl DerivedState {
    pub(crate) fn settle_history(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        indexes: &IndexSet,
        work: &Work,
    ) -> Result<u64, Error> {
        self.graph.inspect_dependencies();
        if !schema.staged_indexes() {
            self.graph
                .settle_eager(work)
                .map_err(crate::derived::signal)?;
            return Ok(0);
        }
        let mut ready = OrderedReady::new();
        ready.seed(self, schema, rows, None)?;
        let parents = Parents::new(rows, None);
        let mut report = DerivedReport::default();
        while self.has_unsettled() {
            let settled = ready.settle_first(
                self,
                schema,
                (rows, indexes, &parents),
                (work, false, false),
                &mut report,
            )?;
            if settled.is_empty() {
                return Err(Error::Corrupt("no dispatchable historical producer"));
            }
            ready.leave(self, &settled);
            let last = self.graph.revision();
            let stamp = Stamp::new(
                last.epoch(),
                CommitSeq::new(last.seq().get().saturating_add(1)),
            );
            let mut entered = Some(Vec::new());
            self.reconcile_children(schema, rows, &settled, &mut entered, stamp)?;
            let departed = std::mem::take(&mut self.departed);
            ready.leave(self, &departed);
            ready.ingest(self, schema, rows, None, entered.into_iter().flatten())?;
        }
        Ok(ready.rank_lookups)
    }
}
