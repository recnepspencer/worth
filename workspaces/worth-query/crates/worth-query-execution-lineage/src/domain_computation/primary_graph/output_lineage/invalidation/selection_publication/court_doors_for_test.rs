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
}
