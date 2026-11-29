//! A performed input joins its canonical source without any output-query projection.
use super::*;
impl ObservationConnection<'_, '_, '_, '_> {
    /// Joins a separately admitted source by complete entity and installed field.
    /// Index construction is O(inputs log inputs) plus installed-locus resolution.
    pub(in super::super) fn require_independent_input(
        &self,
        context: &mut MapKernelContext<'_, '_>,
        source: &WorthQueryApplicationCommittedChanges,
        inputs: &FactPayload,
        diagnostic: &DiagnosticComparisonAdmission<'_>,
        subject: EntityId,
    ) -> Result<(), Stop> {
        let (_memory, handlers) = self.handler_index(context, inputs)?;
        for fact in inputs.iter() {
            checkpoint(context, 1).map_err(MapKernelFailure::Stop)?;
            let Fact::SourceFieldRevision {
                entity_id,
                locator,
                native_revision: Some(revision),
            } = fact
            else {
                continue;
            };
            // The source disclosure admits one original full subject.
            if *entity_id != subject || revision.version() != source.commit_reference().version_id {
                continue;
            }
            let Some(key) = field_key(*entity_id, locator) else {
                continue;
            };
            let start = handlers.partition_point(|handler| handler.key.0 < key);
            for handler in handlers[start..]
                .iter()
                .take_while(|handler| handler.key.0 == key)
            {
                checkpoint(context, 1).map_err(MapKernelFailure::Stop)?;
                if !handler.read.matches_revision(revision.presence()) {
                    continue;
                }
                let Some(owner) = self.layout.entity_name(handler.read.kind) else {
                    continue;
                };
                let mut disclosed = false;
                for projection in diagnostic.graph().projections() {
                    checkpoint(context, 1).map_err(MapKernelFailure::Stop)?;
                    if projection.entity() == owner
                        && projection.aspect() == key.1
                        && projection.field() == key.2
                    {
                        disclosed = true;
                        break;
                    }
                }
                if !disclosed {
                    continue;
                }
                let coordinate = self
                    .layout
                    .resolve_field_coordinate(self.contracts, owner, locator, |work| {
                        checkpoint(context, work)
                    })
                    .map_err(MapKernelFailure::Stop)?;
                if let Some(coordinate) = coordinate
                    && coordinate.entity_kind() == handler.read.kind
                    && handler.read.matches_effect(
                        source
                            .field_effect(context, *entity_id, coordinate)
                            .map_err(MapKernelFailure::Stop)?,
                    )
                {
                    return Ok(());
                }
            }
        }
        Err(MapKernelFailure::Domain(
            Denial::SourceInputUnconnected.into(),
        ))
    }
}
