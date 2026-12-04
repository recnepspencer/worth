//! Preparation of an unpublished product adoption under its publication binding.

use super::WorthQueryProductUnpublishedApplication;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_runtime::facade::execution_runtime::product_world::{
    publication_denial::WorthQueryProductPublicationDenial, WorthQueryPreparedProductPublication,
    WorthQueryProductPublicationBinding,
};
use worth_query_execution_runtime::facade::ports::ProductPublicationBindingInternalPort as _;
use worth_runtime_world::facade::RuntimeWorldSettledRelationalAdoptionDenial;

pub fn prepare_settled_adoption(
    unpublished: &WorthQueryProductUnpublishedApplication,
    binding: &WorthQueryProductPublicationBinding,
    request: &WorthQueryRequestScope,
) -> Result<
    WorthQueryPreparedProductPublication,
    WorthQueryProductPublicationDenial<RuntimeWorldSettledRelationalAdoptionDenial>,
> {
    binding.prepare_settled_relational_adoption_with(request, |cancellation, deadline| {
        unpublished.prepare_settled_relational_adoption(cancellation, deadline)
    })
}
