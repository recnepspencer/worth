use super::{Call, Confined, Error, MemoDisclosure, PinnedSnapshot, Reading, WorthProducer};
use std::sync::Arc;
use worth_exec::Refusals;
use worth_query_decl::encode_atomic;
impl<P> PinnedSnapshot<P> {
    pub(super) fn compute<W: WorthProducer, F: From<Error>>(
        &self,
        disclosure: &MemoDisclosure,
        reading: Reading<'_>,
        produce: impl FnOnce(&Confined<'_, P>) -> Result<W::Output, F>,
        call: &mut Call,
    ) -> Result<(worth_value::Value, W::Output), F> {
        let decl = W::PRODUCER;
        let pinned = &self.pinned;
        // A required producer normally authorizes individual tracked
        // fields. A memo invocation instead grants its whole row footprint.
        if decl.is_required() && decl.memo_footprint().is_none() {
            for &row in decl.read_set() {
                if let Some(entity) = pinned.core.program.entity(row)
                    && entity.field_decls().iter().enumerate().any(|(i, f)| {
                        f.contains_label()
                            && !decl
                                .label_fields()
                                .iter()
                                .any(|id| id.row() == row && id.index() == i)
                    })
                {
                    return Err(Error::OutsideFootprint {
                        reading: decl.name(),
                        row,
                    }
                    .into());
                }
            }
        }
        let snapshot = Self {
            pinned: Arc::new(pinned.for_producer(disclosure.posture, &disclosure.view)),
            refusals: self.refusals.clone(),
            program: self.program,
        };
        let rows = reading.named_rows();
        let evidence = call.evidence.get_mut();
        if pinned.records() {
            super::record::direct(&mut evidence.session, pinned, decl, rows.as_deref());
            evidence.account(pinned);
        }
        let confined = Confined {
            root: self,
            call,
            snapshot: &snapshot,
            reading: decl.name(),
            queries: reading.queries,
            dynamic: reading.dynamic,
            reads: decl.read_set(),
            rows: rows.as_deref(),
            relation: reading.relation,
            fields: decl.memo_footprint().map(|f| f.fields()),
        };
        let refused = || self.refusals.as_ref().map(Refusals::seen);
        let before = refused();
        let settlement = &pinned.core.lowered.settlement;
        let produced = settlement
            .confine(F::from, || produce(&confined))
            .and_then(|output| Ok((encode_atomic(&output).map_err(Error::from)?, output)));
        let incomplete = refused() != before;
        if incomplete && let Some(stop) = self.refusals.as_ref().and_then(Refusals::stop) {
            call.stopped(&Error::from(stop));
        }
        let produced = match call.refusal.take() {
            Some(error) => Err(error.into()),
            None => produced,
        };
        if !pinned.records() {
            return produced;
        }
        let evidence = call.evidence.get_mut();
        let own = snapshot.pinned()?.answer_views()?;
        // The callback may have hidden a refused charge and answered.
        evidence.incomplete |= incomplete;
        // A still-suspended call unwound inside a caught child panic.
        evidence.incomplete |= call.suspended.get() || own.len() != 1;
        evidence.computed(pinned, own)?;
        evidence.release(pinned)?;
        // A transient posture may still release a freshly computed answer
        // but must never be collapsed into a single cached authority.
        evidence.incomplete |= !disclosure.current(pinned)?;
        produced
    }
}
