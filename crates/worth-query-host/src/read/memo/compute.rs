use super::{Call, ConfinedCore, Demanded, Error, MemoDisclosure, PinnedCore, Reading};
use std::sync::Arc;
use worth_query_decl::encode_atomic;
impl PinnedCore {
    pub(super) fn compute<O: worth_query_decl::WorthBinaryValue, R>(
        &self,
        decl: worth_query_decl::ProducerDecl,
        disclosure: &MemoDisclosure,
        reading: Reading<'_>,
        produce: &mut super::Compute<'_, O, R>,
        call: &mut Call<'_>,
    ) -> Result<(worth_value::Value, O), Demanded<R>> {
        let pinned = &self.pinned;
        // A required producer normally authorizes individual tracked
        // fields. A memo invocation instead grants its whole row footprint.
        if decl.is_required() && decl.memo_footprint().is_none() {
            for row in decl.read_set() {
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
        };
        let rows = reading.named_rows();
        let evidence = call.evidence.get_mut();
        if pinned.records() {
            super::record::direct(&mut evidence.session, pinned, decl, rows.as_deref());
            evidence.account(pinned);
        }
        let confined = ConfinedCore {
            root: self,
            call,
            snapshot: &snapshot,
            reading: decl.name(),
            queries: reading.queries,
            dynamic: reading.dynamic,
            reductions: &decl.reduction_inputs(),
            reads: &decl.read_set(),
            rows: rows.as_deref(),
            relation: reading.relation,
            fields: decl.memo_footprint().map(|f| f.fields()),
        };
        call.running().map_err(Demanded::Stopped)?;
        let refusals = call.work.refusals();
        let before = refusals.seen();
        let settlement = &pinned.core.lowered.settlement;
        let produced = settlement
            .confine(Demanded::from, || produce(confined))
            .and_then(|output| Ok((encode_atomic(&output).map_err(Error::from)?, output)));
        let incomplete = refusals.seen() != before;
        // The callback may have carried on past the stop and answered.
        let running = call.running();
        let produced = match (running, call.ended.take()) {
            (_, Some(ended)) => Err(ended.widen()),
            (Err(stop), None) => Err(Demanded::Stopped(stop)),
            (Ok(()), None) => produced,
        };
        if !pinned.records() {
            return produced;
        }
        let evidence = call.evidence.get_mut();
        let own = snapshot.pinned()?.answer_views()?;
        // It may also have hidden a charge only a nested scope refused.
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
