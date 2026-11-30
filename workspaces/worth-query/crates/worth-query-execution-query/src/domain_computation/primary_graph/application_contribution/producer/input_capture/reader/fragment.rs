//! Fragment reads of a capture are its own reads, and their refusals its own.
use super::*;
use crate::domain_computation::primary_graph::{FragmentDenial, Inspecting, View};
use worth_query_declaration::facade::application_schema::fragment::Fragment;
use worth_query_execution_lineage::facade::ports::FragmentInspectionInternalPort as _;

impl<S, B, C> WorthQueryProducerInputReader<'_, '_, '_, S, B, C>
where
    S: ApplicationSchema,
    B: ApplicationMutationBinding<S>,
    C: WorthQueryProducerInputCaptureDefinition<S>,
{
    /// Read this capture's state through one installed fragment. Every read is
    /// a dependency of the capture, and the first refused one stops it: the
    /// capture cannot finish even when the caller discards that error.
    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Inspecting<'_>>, FragmentDenial> {
        self.reader.inspect_fragment(marker, Some(&self.stopped))
    }
}
