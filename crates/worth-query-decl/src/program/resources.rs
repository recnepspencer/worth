//! Typed compile-time resource slots for installed actions (`with = R`),
//! providing zero-`Any`, zero-`unsafe`, O(1) indexed access to home resources.

use std::sync::Arc;

use super::ProgramScope;

/// Program or part `Self` declares typed resource `R` in `resources: [...]`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not declare resource `{R}`",
    label = "this resource is not listed in `resources: [...]`",
    note = "add `{R}` to `resources: [...]` in `worth_program!` (and `worth_part!` if used in a part)"
)]
// v2-guard: law-trait
pub trait HasResource<R: Send + Sync + 'static>: ProgramScope {
    fn get_resource(resources: &Self::Resources) -> &Arc<R>;
    fn set_resource(slots: &mut Self::ResourceSlots, resource: Arc<R>);
}

/// Projects program `Whole`'s finalized resources into `Self`'s resource view.
// v2-guard: law-trait
pub trait ProjectResources<Whole: ProgramScope>: ProgramScope {
    fn project_resources(resources: &Whole::Resources) -> Self::Resources;
}
