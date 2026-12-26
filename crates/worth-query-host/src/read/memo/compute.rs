use super::{Call, Confined, Error, MemoDisclosure, PinnedSnapshot, Reading, WorthProducer};
use std::sync::Arc;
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
        let snapshot = Self {
            pinned: Arc::new(pinned.for_producer(disclosure.posture, &disclosure.view)),
            program: self.program,
        };
        #[cfg(debug_assertions)]
        let scope = pinned.core.lowered.settlement.enter();
        let rows = reading.named_rows();
        let evidence = call.evidence.get_mut();
        let units = rows
            .as_ref()
            .map_or_else(|| decl.read_set().len(), Vec::len);
        evidence.incomplete |=
            !pinned.is_attempt() && !evidence.recording.charge(&pinned.core.memo, units);
        let produced = produce(&Confined {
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
        })
        .and_then(|output| Ok((encode_atomic(&output).map_err(Error::from)?, output)));
        #[cfg(debug_assertions)]
        drop(scope);
        let produced = match call.refusal.take() {
            Some(error) => Err(error.into()),
            None => produced,
        };
        if pinned.is_attempt() {
            // The preview releases the shared observation at callback exit.
            return produced;
        }
        let evidence = call.evidence.get_mut();
        evidence.recording = Default::default();
        let own = snapshot.pinned().answer_views()?;
        // A still-suspended call unwound inside a caught child panic.
        evidence.incomplete |= call.suspended.get() || own.len() != 1;
        evidence.computed(own);
        evidence.release(pinned)?;
        // A transient posture may still release a freshly computed answer
        // but must never be collapsed into a single cached authority.
        evidence.incomplete |= !disclosure.current(pinned)?;
        produced
    }
}
