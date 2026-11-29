//! Typed associations resolve genuine source and probe owners at installation.
use std::marker::PhantomData;

use crate::application_query::ApplicationQueryBinding;
use crate::application_schema::{
    ApplicationEntityMarkerIdentity, ApplicationReadableScalarValueBinding, ApplicationSchema,
};

/// One application-owned provider contract. This declares no live root or read authority.
pub trait ApplicationManagedIndexBinding<Schema: ApplicationSchema>: Sized + 'static {
    type SourceBinding: ApplicationQueryBinding<Schema>;
    type ProbeBinding: ApplicationReadableScalarValueBinding;
    type Entity: ApplicationEntityMarkerIdentity<Schema>;

    const NAME: &'static str;
    const PROVIDER: &'static str;
    const PROVIDER_VERSION: u32;
    /// Ordered predecessor reuse requires one forward ordered-events root.
    const SOURCE_SCOPE: super::ApplicationManagedIndexSourceScope =
        super::ApplicationManagedIndexSourceScope::SameAdmittedScope;
    /// If authored, the exact stored order relation expected by the Source.
    const ORDERED_PREDECESSOR_RELATION: Option<&'static str> = None;
    /// Source structure only; this grants no complete query or narrowed influence.
    const STRUCTURE: super::ApplicationManagedIndexSourceStructure =
        super::ApplicationManagedIndexSourceStructure::Opaque;
    const MEMBERSHIP: super::ApplicationManagedIndexMembership =
        super::ApplicationManagedIndexMembership::Candidates;

    /// Additional public maintenance; invariant requirements remain independent.
    const MAINTENANCE: super::ApplicationManagedIndexMaintenance =
        super::ApplicationManagedIndexMaintenance::WhenRequired;

    /// Optional exact row-local domain meaning, separately requested by consumers.
    const REFINEMENT: Option<super::ApplicationManagedIndexRefinement> = None;

    #[doc(hidden)]
    fn descriptor() -> super::ApplicationManagedIndexBindingDescriptor {
        super::ApplicationManagedIndexBindingDescriptor::of::<Schema, Self>()
    }

    fn reference() -> ApplicationManagedIndexRef<Schema, Self> {
        ApplicationManagedIndexRef {
            name: Self::NAME,
            _marker: PhantomData,
        }
    }
}

/// A descriptive typed selector. Ordinary reads still require installed session admission.
pub struct ApplicationManagedIndexRef<Schema, Index> {
    name: &'static str,
    _marker: PhantomData<fn() -> (Schema, Index)>,
}

impl<S, I> ApplicationManagedIndexRef<S, I> {
    pub const fn name(&self) -> &'static str {
        self.name
    }
}
impl<S, I> Copy for ApplicationManagedIndexRef<S, I> {}
impl<S, I> Clone for ApplicationManagedIndexRef<S, I> {
    fn clone(&self) -> Self {
        *self
    }
}
