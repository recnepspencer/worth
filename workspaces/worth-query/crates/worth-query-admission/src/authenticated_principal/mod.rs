mod adapter;
mod adapter_identity;
mod admission;
mod candidate;
mod denial;
pub(crate) mod impersonation;
mod local_process;
mod proof;
mod request_scope;
mod vocabulary;

pub use adapter::{
    WorthQueryAuthenticationAdapter, WorthQueryAuthenticationFuture,
    WorthQuerySynchronousAuthenticationAdapter,
};
pub use adapter_identity::WorthQueryAuthenticationAdapterIdentity;
pub use admission::{
    admit_authentication_adapter, admit_synchronous_authentication_adapter,
    WorthQueryAdmittedAuthenticationAdapter, WorthQueryAuthenticationAdapterAdmission,
    WorthQueryAuthenticationAdapterAdmissionDenial,
};
pub use candidate::{
    WorthQueryPrincipalAttribute, WorthQueryValidatedExternalPrincipal,
    WorthQueryValidatedExternalPrincipalDenial,
};
pub use denial::{
    WorthQueryAuthenticationAdapterFailure, WorthQueryAuthenticationAdapterFailureKind,
    WorthQueryAuthenticationDenial, WorthQueryAuthenticationDenialKind,
};
pub use local_process::WorthQueryLocalProcessPrincipal;
pub use proof::WorthQueryAuthenticatedExternalPrincipal;
pub use request_scope::{
    WorthQueryCancellationSource, WorthQueryCancellationToken, WorthQueryRequestInterruption,
    WorthQueryRequestScope, WorthQueryRequestTimeRemaining,
};
pub use vocabulary::{WorthQueryAuthenticationAudience, WorthQueryAuthenticationMethod};

#[cfg(test)]
mod tests;

mod monotonic_clock;
pub use monotonic_clock::*;
