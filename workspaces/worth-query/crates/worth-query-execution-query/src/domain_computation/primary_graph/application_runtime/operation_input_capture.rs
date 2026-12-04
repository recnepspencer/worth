//! Initiating capture owns one admitted typed payload through its LAST shared input owner.
use crate::domain_computation::primary_graph::request_allocation_control::RequestAllocationControl;
use worth_execution::{ExecutionAllocationDenial, ExecutionArray, ExecutionArrayBuilder};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::{
    application_operation::ApplicationEncodedInput,
    application_schema::ApplicationStructuredValueBinding,
};
use worth_query_declaration::native_input_capture::{encode_native_input, NativeImmutableInput};
use worth_query_execution_runtime::facade::WorthQueryOperationInputCaptureDenial;

struct FrozenInput<Value> {
    payload: ExecutionArray<Value>,
}
impl<Value: 'static> NativeImmutableInput<Value> for FrozenInput<Value> {
    fn value(&self) -> &Value {
        &self.payload.elements()[0]
    }
}
/// Borrows original meaning until one checked payload and its identity are sealed.
/// Charges only native typed payload, not nested user Clone heaps or Arc metadata.
pub fn freeze_operation_input<InputBinding>(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    request: &WorthQueryRequestScope,
    original: &InputBinding::Value,
) -> Result<ApplicationEncodedInput<InputBinding>, WorthQueryOperationInputCaptureDenial>
where
    InputBinding: ApplicationStructuredValueBinding,
    InputBinding::Value: Clone + serde::Serialize + Send + Sync,
{
    use worth_query_execution_runtime::facade::WorthQueryOperationInputCaptureDenial as Denial;
    let control = RequestAllocationControl::new(request, execution.allocation_policy());
    let mut payload =
        ExecutionArrayBuilder::allocate(1, control.policy()).map_err(Denial::Allocation)?;
    payload.push(original.clone()).map_err(Denial::Allocation)?;
    let payload = payload.seal().map_err(Denial::Allocation)?;
    let encoded = encode_native_input(FrozenInput { payload }).map_err(Denial::Encoding)?;
    control.policy().check_live().map_err(Denial::Allocation)?;
    Ok(encoded)
}
