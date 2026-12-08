//! Declared query Parents and their producer-relative Source basis.
use worth_query_declaration::facade::{
    application_query::{
        ApplicationManagedIndexQueryIntent, ApplicationQueryBinding,
        ApplicationQueryBindingReference,
    },
    application_schema::ApplicationSchema,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum ProducerIndexBasis {
    AuthoredSource,
    PriorCommittedOutput,
    SettledParent,
}

impl ProducerIndexBasis {
    pub(crate) const fn identity(self) -> &'static str {
        match self {
            Self::AuthoredSource => "authored-source",
            Self::PriorCommittedOutput => "prior-committed-output",
            Self::SettledParent => "settled-parent",
        }
    }
}

/// One managed Parent declared by a producer. Home admission verifies the
/// Parent against the operation and the installed Source and output inventory.
pub struct WorthQueryProducerManagedIndexRead {
    pub(crate) basis: ProducerIndexBasis,
    pub(crate) binding: &'static str,
    pub(crate) reference: fn() -> ApplicationQueryBindingReference,
}

impl WorthQueryProducerManagedIndexRead {
    /// Read an authored Source at the producer's current candidate.
    pub const fn authored_source<S, B>() -> Self
    where
        S: ApplicationSchema,
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationManagedIndexQueryIntent<S, Binding = B>,
    {
        Self::of::<S, B>(ProducerIndexBasis::AuthoredSource)
    }

    /// Read this producer's own outputs from its committed before basis.
    pub const fn prior_committed_output<S, B>() -> Self
    where
        S: ApplicationSchema,
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationManagedIndexQueryIntent<S, Binding = B>,
    {
        Self::of::<S, B>(ProducerIndexBasis::PriorCommittedOutput)
    }

    /// Start commutation from the target parent's committed output. The
    /// producer must derive the same output as a fresh evaluation of the merged inputs.
    pub const fn settled_parent<S, B>() -> Self
    where
        S: ApplicationSchema,
        B: ApplicationQueryBinding<S>,
        B::Input: ApplicationManagedIndexQueryIntent<S, Binding = B>,
    {
        Self::of::<S, B>(ProducerIndexBasis::SettledParent)
    }

    const fn of<S: ApplicationSchema, B: ApplicationQueryBinding<S>>(
        basis: ProducerIndexBasis,
    ) -> Self {
        Self {
            basis,
            binding: B::IDENTITY,
            reference: ApplicationQueryBindingReference::of::<S, B>,
        }
    }
}
