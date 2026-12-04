//! Opaque identity of the actual installed selection witness.
use super::*;

impl SourceInvalidationOwner {
    #[doc(hidden)]
    pub fn output_selection_witness_for_test(
        &self,
        selected: &PositionedRelationalSnapshot,
        source: &SemanticSource,
    ) -> Result<Option<(Arc<dyn Send + Sync>, usize)>, CompanionPreflightStop> {
        let image = self.selection_publication_image(selected)?;
        Ok(publication(image.as_deref(), source).map(|witness| {
            let identity: Arc<dyn Send + Sync> = witness.clone();
            (identity, witness.settlement.slot())
        }))
    }

    /// Records `events` of one source, as completions with a partition or
    /// readmissions without one, on an empty mark image. A reader observed the
    /// witness before event `observed_before`; returns whether it is late.
    #[doc(hidden)]
    pub fn selection_lateness_for_test(
        events: &[(Arc<RecordedSettlementIdentity>, Option<[u8; 32]>)],
        observed_before: usize,
        overlaid: &[[u8; 32]],
        registrant: ProductCoordinate,
    ) -> Result<bool, CompanionPreflightStop> {
        let source = events.first().expect("at least one publication").0.source();
        let mut state = MarkState::initial();
        let mut observed = None;
        for (index, (identity, partition)) in events.iter().enumerate() {
            if index == observed_before {
                observed = publication(Some(&state), source).cloned();
            }
            assert_eq!(identity.source(), source, "one family source");
            record(&mut state, identity, *partition, false)?;
        }
        if observed_before == events.len() {
            observed = publication(Some(&state), source).cloned();
        }
        Ok(late_after(
            publication(Some(&state), source),
            observed.as_ref(),
            overlaid,
            registrant,
        ))
    }
}
