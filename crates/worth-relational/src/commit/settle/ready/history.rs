//! A historical graph settles privately against immutable rows. Only newly
//! declared children enter after seeding. No publication, speculation or
//! movement of an emitted row is possible here.
use super::{DerivedReport, DerivedState, Error, IndexSet, OrderedReady, RowSpace, Schema, Work};
use crate::derived::Attempt;
use crate::schema::{AttemptScope, Parents};
use worth_id::{CommitSeq, Stamp};

impl DerivedState {
    pub(crate) fn settle_history(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        indexes: &IndexSet,
        work: &Work,
    ) -> Result<u64, Error> {
        let mut ready = OrderedReady::new();
        ready.seed(self, schema, rows, None)?;
        let shared = crate::schema::Shared::new(&|_, _| Ok(None));
        let parents = Parents::new(rows, None, &shared);
        let mut report = DerivedReport::default();
        let mut attempt = Attempt::new(AttemptScope::Rehearsal, schema);
        while self.has_unsettled() {
            let mut wave = ready.frontier(schema, std::iter::empty(), true)?;
            ready.canonical(self, &mut wave.nodes);
            let (settled, _) = self.settle_bucket(
                &wave.nodes,
                (rows, indexes),
                work,
                &mut report,
                &mut attempt,
                (&parents, &Default::default()),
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
        attempt.keep();
        Ok(ready.rank_lookups)
    }
}
