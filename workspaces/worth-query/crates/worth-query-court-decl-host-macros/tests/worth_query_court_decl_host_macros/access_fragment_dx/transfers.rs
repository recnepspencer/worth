//! A shipment whose access is two shared fragments and nothing inline; they
//! overlap on the bin's on-hand read and write.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::application_schema::UnitApplicationValueBinding;
use worth_query_decl::facade::WorthQueryAction;
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget,
    WorthQueryOperationBodyDenial,
};

use super::schema::*;

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = StockSchema, context = Desk, namespace = STOCK, member,
    input = ShipInput, operation = ShipOp, binding = ShipBinding, delivery = Shipped,
    result = UnitApplicationValueBinding, decision = ShipDecision, program,
    access(include: [
        super::posting::stock_posting_access,
        super::posting::movement_record_access,
    ];)
)]
pub struct Ship {
    #[worth_query(scope = BinRow::COL.bin_id)]
    pub bin: u64,
    pub quantity: u64,
    pub movement: u64,
}

pub struct ShipDecision {
    target: WorthQueryInvariantMutationTarget<StockSchema, Bin>,
    remaining: u64,
}

pub struct Shipper;

impl OperationHandler<StockSchema, ShipBinding> for Shipper {
    fn decide(
        &self,
        input: &Ship,
        reader: &mut DecisionReader<'_, '_, '_, StockSchema, ShipBinding>,
    ) -> Result<ShipDecision, HandlerFailure<WorthQueryOperationBodyDenial>> {
        let observed = reader
            .resolve_entity(BinRow::COL.bin_id, input.bin)
            .and_then(|bin| {
                let on_hand = reader.field(&bin, BinRow::COL.on_hand)?;
                Ok((reader.write_target(&bin)?, on_hand.unwrap_or_default()))
            });
        match observed {
            Ok((target, on_hand)) => Ok(ShipDecision {
                target,
                remaining: on_hand.saturating_sub(input.quantity),
            }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &Ship,
        decision: ShipDecision,
        writer: &mut CandidateWriter<'_, StockSchema, ShipBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let key = format!("movement-{}", input.movement);
        let entity_key =
            WorthQueryApplicationEntityKey::new(key.clone()).expect("movement keys are valid");
        let written = writer.projected_entity(&decision.target).and_then(|bin| {
            writer.write_field(&bin, BinRow::COL.on_hand, decision.remaining)?;
            let movement =
                writer.create_entity_in_context(&bin, Movement::reference(), entity_key)?;
            writer.initialize_field(&movement, MovementRow::COL.movement_id, input.movement)?;
            writer.initialize_field(&movement, MovementRow::COL.moved, input.quantity)?;
            writer.link(BinMovements::reference(), key, &bin, &movement)
        });
        match written {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

impl worth_query_decl::facade::application_schema::OperationWrites<ShipOp>
    for <BinRow as ::worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { ::worth_query_decl::facade::application_schema::fragment::column_member("on_hand") },
    >>::WriteMarker
{
}
