//! What a transaction's transition decides for it: the registry row its
//! operation fixed when it began, read by every spine law the transaction
//! passes through, and the whole-branch reconcile that row may demand.

use super::{tx::Tx, FieldReader};
use crate::constraints::{check_stage, review_by_law, FloorCheck, RuleRead};
use crate::lifecycle::Transition;
use crate::schema::InvariantSetDigest;
use crate::Error;
use worth_exec::Work;

impl Tx {
    /// The transition this transaction makes.
    pub fn transition(&self) -> Transition {
        self.transition
    }

    /// Whether the commit checked every row rule over the whole branch, and
    /// so stamps the program's rule set even with no writes.
    pub fn reconciles(&self) -> bool {
        self.reconciles
    }

    /// Rebuild from the current authored prefix on every checked stage.
    /// Every rule charges `work`, the ledger the settlement before it spent.
    pub fn check(&mut self, work: &Work) -> Result<(), Error> {
        work.checkpoint()?;
        self.follow_written_edges()?;
        let changes = self.rows.changes()?;
        let edits = self.floor_edits()?;
        let preview = match &self.previewer {
            Some(observes) if !edits.is_empty() => Some((observes, self.candidate_rows(&changes)?)),
            _ => None,
        };
        let floors = FloorCheck::Draft {
            base: &self.indexes,
            edits,
            probes: self.probes.get_mut(),
            preview,
        };
        let audience = self.authority.disclosure_audience();
        let mut disclose = |rows: &mut crate::rows::Draft, id, read: RuleRead<'_>| {
            let fields = match &read {
                RuleRead::Row(fields) => *fields,
                RuleRead::Membership(aspect) => std::slice::from_ref(aspect),
            };
            if let Some(sees) = &self.previewer {
                // A deleted subject or prior endpoint has only its committed
                // sides to disclose. Survivors must also pass in their new scope.
                let candidate = rows
                    .peek(&crate::rows::directory_key(id))?
                    .is_some()
                    .then_some(&*rows);
                for &field in std::iter::once(&crate::rows::PRESENCE).chain(fields) {
                    if !sees(id, crate::constraints::Observation::Field(field, candidate))? {
                        return Ok(false);
                    }
                }
            }
            let Some(audience) = audience else {
                return Ok(true);
            };
            if let RuleRead::Membership(aspect) = read {
                // Only the disclosed predicate fences skipped keys. In particular
                // deletion of an invisible candidate cannot cause a writer retry.
                return super::probes::visibility(
                    &self.schema,
                    Some(audience),
                    rows.base(),
                    self.home.base(),
                    aspect,
                )(id);
            }
            let mut reader = FieldReader {
                rows,
                home: &mut self.home,
                schema: &self.schema,
                audience,
                committed: true,
                prefix: None,
            };
            Ok(reader
                .opening_aspects(id, fields, None)?
                .is_some_and(|bits| bits.into_iter().all(|b| b)))
        };
        let access = crate::constraints::RuleAccess {
            audience,
            disclose: &mut disclose,
        };
        let target = self.schema.invariant_digest();
        let reconciled = self.reconciles || self.reference.reconciled.covers(target);
        let markers_ready = self.reconciles
            || self
                .base
                .commit(self.reference.head)?
                .reconciled
                .covers(target);
        check_stage(
            &self.schema,
            &mut self.rows,
            &changes,
            (self.transition.laws(), reconciled, markers_ready),
            (floors, access, work),
            self.previewer.as_ref(),
        )
    }

    /// Runs the whole-branch check this transaction's transition demands
    /// of rows carrying the rule-set stamp `carried` (a merge's source, or
    /// the branch's own), and stamps the commit reconciled when it ran.
    pub fn reconcile(&mut self, carried: InvariantSetDigest) -> Result<(), Error> {
        self.prepare_with(self.base.worker_policy(), |tx, work| {
            tx.review(carried, work)
        })
    }

    /// [`reconcile`](Self::reconcile) for a preview: the rules charge `work`
    /// and stop with it.
    pub fn review(&mut self, carried: InvariantSetDigest, work: &Work) -> Result<(), Error> {
        let schema = self.schema.clone();
        if !self
            .transition
            .laws()
            .reconcile
            .required(carried.covers(schema.invariant_digest()))
        {
            return Ok(());
        }
        if !schema.topological_ranks().is_empty() {
            super::settle::settle_graph(self)?;
        }
        let edits = self.floor_edits()?;
        let floors = FloorCheck::Draft {
            base: &self.indexes,
            edits,
            probes: self.probes.get_mut(),
            preview: None,
        };
        let rows = (&mut self.rows, &mut self.home);
        if review_by_law((self.transition, carried), &schema, rows, floors, work)? {
            self.reconciles = true;
        }
        Ok(())
    }
}
