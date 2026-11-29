use super::*;
use crate::{ConsumerPrincipalBinding, ExternalPrincipalMapping, PlanarMutationScope, Principal};
use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;

use worth_query_decl::facade::{application_operation::*, application_schema::*};

pub struct PriorCycleAdjustmentBinding<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> ApplicationMutationBinding<Schema>
    for PriorCycleAdjustmentBinding<Schema>
{
    type Input = PriorCycleAdjustment;
    type InputBinding = PriorCycleAdjustmentInputBinding;
    type Result = PriorCycleAdjustmentResult;
    type ResultBinding = PriorCycleAdjustmentResultBinding;
    type IdempotencyKey = u64;
    type Operation = AdjustPriorCycle;
    type Decision = super::handler::decision::PriorCycleDecision<Schema>;
    type Denial = PriorCycleAdjustmentDenial;
    type DenialBinding = PriorCycleAdjustmentDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = PlanarMutationScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<crate::PlanarQuery>;

    const IDENTITY: &'static str = "worth.query.certification.prior-cycle-adjustment.v2";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.prior-cycle-adjustment-handler.v2";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.prior-cycle-adjustment-command.v1";

    fn scope_field() -> BodyKey {
        select_field::<_, _, _, String, _, _>(
            crate::TopologyRecords,
            Body,
            crate::PlanarPosition,
            "BodyKey",
        )
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        ConsumerPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ConsumerPrincipalBinding::reference()
    }
}

impl<Schema: TopologySchemaBinding> ApplicationMutationIntent<Schema> for PriorCycleAdjustment {
    type Binding = PriorCycleAdjustmentBinding<Schema>;

    fn input(&self) -> &Self {
        self
    }

    fn scope_binding(&self) -> PlanarMutationScope {
        PlanarMutationScope::new(
            select_field::<_, _, _, String, _, _>(
                crate::TopologyRecords,
                Body,
                crate::PlanarPosition,
                "BodyKey",
            ),
            self.scope_key.clone(),
        )
    }
}
