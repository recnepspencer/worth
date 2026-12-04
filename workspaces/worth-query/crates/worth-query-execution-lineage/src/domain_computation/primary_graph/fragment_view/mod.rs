//! Fragment-facing code is independent of the installed schema's Rust type.

pub mod access;
#[cfg(test)]
mod declaration_contract;
pub mod denial;
pub mod entity;
pub(crate) mod erased_reader;
pub use erased_reader::{ErasedDecisionFragmentReader, ErasedProducerFragmentReader};
pub mod group_read;
pub mod owned;
pub mod read;
pub mod relation;
pub mod write;

pub use access::{AdmittedReadPort, ContentAttachment, ContentScope, ReadPort, WritePort};
pub use access::{BeforeBasis, CurrentBasis, Inspecting, Reading, RefusalRetention, Writing};
pub use denial::FragmentDenial;
pub use entity::{CandidateEntity, ObservedEntity, ObservedTarget};
pub use entity::{ErasedCandidate, ErasedObserved};
#[doc(hidden)]
pub use read::Readable;
use std::marker::PhantomData;
use worth_query_declaration::facade::application_schema::fragment::{Fragment, FragmentDefinition};

/// The access loan preserves Query's decision/read and candidate/write phases.
/// The schema is checked at acquisition and does not parameterize this view.
pub struct View<'a, F: Fragment, Access> {
    pub(crate) definition: &'a FragmentDefinition,
    pub(crate) access: Access,
    marker: PhantomData<fn() -> F>,
}

impl<'a, F: Fragment, Port: ReadPort + ?Sized, Basis> View<'a, F, Reading<'a, Port, Basis>> {
    pub(crate) fn reading(
        definition: &'a FragmentDefinition,
        access: &'a mut Port,
        refusals: Option<&'a dyn RefusalRetention>,
    ) -> Self {
        Self {
            definition,
            access: Reading::new(access, refusals),
            marker: PhantomData,
        }
    }
}
impl<'a, F: Fragment> View<'a, F, Writing<'a>> {
    pub(crate) fn writing(
        definition: &'a FragmentDefinition,
        access: &'a mut dyn WritePort,
        content: Option<ContentScope<'a>>,
    ) -> Self {
        Self {
            definition,
            access: Writing {
                port: access,
                content,
            },
            marker: PhantomData,
        }
    }
}

/// Crate-boundary internal port that opens a read-only view over an operation
/// reader. The caller states the basis its reader is projected at.
/// Never exported on `worth-query-execution::facade` or Host.
pub trait FragmentInspectionInternalPort {
    fn inspect_fragment<'a, F: Fragment, Basis>(
        &'a mut self,
        marker: F,
        refusals: Option<&'a dyn RefusalRetention>,
    ) -> Result<View<'a, F, Inspecting<'a, Basis>>, FragmentDenial>;
}

/// Crate-boundary internal port for constructing fragment write views.
/// Never exported on `worth-query-execution::facade` or Host.
pub trait FragmentWritingViewInternalPort<'a, F: Fragment>: Sized {
    fn from_writing(
        definition: &'a FragmentDefinition,
        access: &'a mut dyn WritePort,
        content: Option<ContentScope<'a>>,
    ) -> Self;
}

impl<'a, F: Fragment> FragmentWritingViewInternalPort<'a, F> for View<'a, F, Writing<'a>> {
    fn from_writing(
        definition: &'a FragmentDefinition,
        access: &'a mut dyn WritePort,
        content: Option<ContentScope<'a>>,
    ) -> Self {
        Self::writing(definition, access, content)
    }
}

pub(crate) mod owned_relation_request;
