//! One installed fragment check opens the current Query phase's view.

use super::super::fragment_view::{
    ContentScope, FragmentDenial, Reading, View, WritePort, Writing,
};
use super::{CandidateWriter, DecisionReader};
use std::marker::PhantomData;
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{fragment::Fragment, ApplicationSchema},
};
pub use worth_query_execution_lineage::facade::ports::ErasedDecisionFragmentReader;
use worth_query_execution_lineage::facade::ports::FragmentWritingViewInternalPort as _;

impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> DecisionReader<'_, '_, '_, S, B> {
    /// Lends fragment reads under this decision's exact admission.
    pub fn erased_fragment_reader(&mut self) -> ErasedDecisionFragmentReader<'_, S> {
        self.reader.erased_decision_fragment_reader()
    }

    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Reading<'_>>, FragmentDenial> {
        self.reader.fragment(marker)
    }
}
impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> CandidateWriter<'_, S, B> {
    /// Lends fragment writes under this candidate's exact admission.
    pub fn erased_fragment_writer(&mut self) -> ErasedCandidateFragmentWriter<'_, S> {
        ErasedCandidateFragmentWriter {
            port: self.candidate,
            content: ContentScope {
                execution: self.execution,
                bindings: self.value_bindings,
            },
            schema: PhantomData,
        }
    }
    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Writing<'_>>, FragmentDenial> {
        open_writing(
            self.candidate,
            ContentScope {
                execution: self.execution,
                bindings: self.value_bindings,
            },
            marker,
        )
    }
}

/// Fragment effects for one admitted candidate, independent of its operation binding.
pub struct ErasedCandidateFragmentWriter<'a, S: ApplicationSchema> {
    port: &'a mut dyn WritePort,
    content: ContentScope<'a>,
    schema: PhantomData<fn() -> S>,
}

impl<S: ApplicationSchema> ErasedCandidateFragmentWriter<'_, S> {
    pub fn fragment<F: Fragment>(
        &mut self,
        marker: F,
    ) -> Result<View<'_, F, Writing<'_>>, FragmentDenial> {
        open_writing(self.port, self.content, marker)
    }
}

fn open_writing<'a, F: Fragment>(
    port: &'a mut dyn WritePort,
    content: ContentScope<'a>,
    marker: F,
) -> Result<View<'a, F, Writing<'a>>, FragmentDenial> {
    let definition = content
        .bindings
        .fragment(marker)
        .ok_or(FragmentDenial::NotInstalled { fragment: F::NAME })?;
    Ok(View::from_writing(definition, port, Some(content)))
}
