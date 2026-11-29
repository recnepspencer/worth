mod descriptors;
mod metadata;
mod runtime;
mod slots;

pub use descriptors::{IdentityBindingDescriptor, QueryBindingDescriptor};
pub use metadata::{
    BindingError, BindingFailureClass, NonIdentityBindingMetadata, NonIdentityBindingMetadataKey,
};
pub use runtime::resolve_bindings;
pub use runtime::{
    BindingRequirement, BindingRequirements, BindingResolution, BindingResolutionError,
    BoundBinding, BoundBindings,
};
pub use slots::{QueryBindingSlot, QueryBindingSubject};
