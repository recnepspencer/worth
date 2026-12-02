//! Dispatching an order sends it to the vendor's ERP gateway as an external
//! effect; issuing or holding one runs only under a workflow's authority.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::{
        ApplicationWorkflowExecutionRequirements, NoApplicationMutationOutputs,
    },
    application_schema::{fragment::*, *},
    worth_query_effect, worth_query_mutation_binding, worth_query_operation,
    worth_query_structured_value_binding, WorthQueryAction,
};
use worth_query_host::facade::{
    domain::{BoundaryProtocolIdentity, BoundaryProtocolVersion},
    primary_graph::*,
};

use super::schema::*;
use super::{execution, Failure};

pub const ERP_CORRELATION_FAMILY: &str = "program-home-dispatch-erp";
pub const DISPATCHED: &str = "DISPATCHED";

worth_query_structured_value_binding!(pub ErpNoticeBinding for u64 {
    identity: "program-home-dispatch.dx.erp-notice.v1"
});
impl ApplicationExternalEffectBinding for ErpNoticeBinding {
    const PROTOCOL: ApplicationExternalEffectProtocol = ApplicationExternalEffectProtocol::new(
        BoundaryProtocolIdentity::new("program-home-dispatch.dx.erp-po"),
        BoundaryProtocolVersion::new(1),
    );
    const MAX_EXTERNAL_BYTES: u64 = 8;

    fn external_effect_bytes(total_cents: &u64) -> Vec<u8> {
        total_cents.to_be_bytes().to_vec()
    }
}
worth_query_effect!(pub ErpDispatch for DeskSchema, payload ErpNoticeBinding);

/// Records the order's final total, marks it dispatched and sends the total
/// to the vendor's ERP gateway in the same commit.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = DeskSchema, context = Desk, namespace = DESK, member,
    input = DispatchOrderInput, operation = DispatchOrderOp, binding = DispatchOrderBinding,
    delivery = OrderDispatched, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Order>, program, principal_only,
    access(
        read_entities: [Order];
        read_fields: [OrderRow::COL.po_number];
        reads_records: [OrderFacts];
        writes: [OrderRow::COL.total_cents, OrderRow::COL.state];
        emits: [ErpDispatch];
    )
)]
pub struct DispatchOrder {
    #[worth_query(scope = OrderRow::COL.po_number)]
    pub po_number: String,
    pub total_cents: u64,
}

pub fn dispatch_definition(
) -> ApplicationOperationDefinition<DeskSchema, DispatchOrderOp, DispatchOrder> {
    DispatchOrderOp::reference()
        .definition()
        .external_effect(
            ErpDispatch::reference(),
            WorthQueryExternalEffectCorrelationFamily::new(ERP_CORRELATION_FAMILY)
                .expect("the ERP correlation family is an atomic identity"),
        )
        .no_aftermath()
        .finish()
}

pub struct DeskHandler;

impl OperationHandler<DeskSchema, DispatchOrderBinding> for DeskHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[
            WorthQueryOperationDurableCapability::RelationalMutation,
            WorthQueryOperationDurableCapability::ExternalEmission,
            WorthQueryOperationDurableCapability::ExternalDispatch,
        ])
    }

    fn decide(
        &self,
        input: &DispatchOrder,
        reader: &mut DecisionReader<'_, '_, '_, DeskSchema, DispatchOrderBinding>,
    ) -> Result<ObservedTarget<Order>, Failure> {
        let po_number = OrderRow::COL.po_number.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let order = view
            .resolve(po_number, input.po_number.clone())
            .map_err(execution)?;
        view.read(&order, OrderFacts, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&order).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &DispatchOrder,
        order: ObservedTarget<Order>,
        writer: &mut CandidateWriter<'_, DeskSchema, DispatchOrderBinding>,
    ) -> Result<(), Failure> {
        let edit = OrderDispatchEdit {
            total_cents: FieldEdit::Set(input.total_cents),
            state: FieldEdit::Set(DISPATCHED.to_owned()),
        }
        .into_edit()
        .map_err(execution)?;
        {
            let mut view = writer.fragment(Records).map_err(execution)?;
            let order = view.target(&order).map_err(execution)?;
            view.apply_edit(&order, OrderFacts, edit)
                .map_err(execution)?;
        }
        writer
            .emit_external(ErpDispatch::reference(), input.total_cents)
            .map_err(execution)
    }
}

/// Issues an order a workflow released; the derive declares the guard.
#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = DeskSchema, context = Desk, namespace = DESK, member,
    input = IssueOrderInput, operation = IssueOrderOp, binding = IssueOrderBinding,
    result = UnitApplicationValueBinding, decision = ObservedTarget<Order>,
    workflow_requirements = ApplicationWorkflowExecutionRequirements::occurrence_only(),
)]
pub struct IssueOrder {
    #[worth_query(scope = OrderRow::COL.po_number)]
    pub po_number: String,
}

/// Holds an order for review; the hand-written binding is scoped by the same
/// record column the derive takes, with no nameable selection type.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HoldOrder {
    pub po_number: String,
}
worth_query_structured_value_binding!(pub HoldOrderInput for HoldOrder {
    identity: "program-home-dispatch.dx.hold.input.v1"
});
worth_query_operation!(pub HoldOrderOp for DeskSchema, input HoldOrderInput);

fn held_order(hold: &HoldOrder) -> String {
    hold.po_number.clone()
}

worth_query_mutation_binding!(
    pub HoldOrderBinding for HoldOrder, schema DeskSchema, context Desk,
    identity "program-home-dispatch.dx.hold.binding.v1",
    input HoldOrderInput, operation HoldOrderOp, result UnitApplicationValueBinding,
    decision ObservedTarget<Order>,
    handler identity "program-home-dispatch.dx.hold.handler.v1",
    workflow_authority required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::occurrence_only(),
    outputs NoApplicationMutationOutputs,
    scope OrderRow::COL.po_number, value held_order,
);
