//! Select the head, admit the asker, then resolve the request and read
//! verdicts from admission's capability observation. Nothing here is
//! retained, reserved or written.
//!
//! The order is the ability eligibility disclosure rule: the asker is
//! admitted before any request resolves, and a roster's disclosure is
//! decided before the request resolves. Capability eligibility reads the
//! branch head only: grant validity is judged at the trusted instant of the
//! question, so a pinned commit's grants would be judged against a clock
//! that describes neither that commit nor now.

use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;

use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;

use super::prepared::PreparedCapabilityEligibility;

type Prepared<'a, 'runtime, Schema, Context, Capability, Input> = PreparedCapabilityEligibility<
    'a,
    'runtime,
    Schema,
    Context,
    <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
    <Input as ApplicationCapabilityRequest<Schema, Capability>>::Context,
>;

mod coordination;
