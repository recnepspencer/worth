//! Explicit operation and handler for deleting one installed asset.
use super::*;

#[derive(Clone, Debug, WorthValue)]
pub struct DeleteAsset {
    pub floor: String,
    pub key: u64,
}
worth_query_structured_value_binding!(pub DeleteAssetInput for DeleteAsset {
    identity: "hard_dx.shop.delete_input.v1",
    capture_input: true
});
worth_query_operation!(pub DeleteAssetOp for ShopFloorSchema, input DeleteAssetInput;
    access {
        read_entities: [Floor, Asset];
        read_fields: [FloorFactsRow::COL.floor_id, AssetFactsRow::COL.asset_key];
        read_relations: [ContainsAsset];
        deletes: [Asset];
        unlinks: [ContainsAsset];
    }
);
fn delete_scope(input: &DeleteAsset) -> String {
    input.floor.clone()
}
pub struct DeleteDecision {
    floor: WorthQueryInvariantMutationTarget<ShopFloorSchema, Floor>,
    asset: WorthQueryInvariantMutationTarget<ShopFloorSchema, Asset>,
}
worth_query_mutation_binding!(pub DeleteAssetBinding for DeleteAsset, schema ShopFloorSchema, context ShopContext,
    identity "hard_dx.shop.delete_binding.v1", input DeleteAssetInput,
    operation DeleteAssetOp, result BodyResultBinding,
    decision DeleteDecision,
    handler identity "hard_dx.shop.delete_handler.v1", program required,
    outputs NoApplicationMutationOutputs,
    scope FloorFactsRow::COL.floor_id, value delete_scope,
);
pub struct DeleteAssetHandler;
impl OperationHandler<ShopFloorSchema, DeleteAssetBinding> for DeleteAssetHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[])
    }
    fn decide(
        &self,
        input: &DeleteAsset,
        reader: &mut DecisionReader<'_, '_, '_, ShopFloorSchema, DeleteAssetBinding>,
    ) -> Result<DeleteDecision, HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let floor = reader.resolve_entity(FloorFactsRow::COL.floor_id, input.floor.clone())?;
            let asset = reader.resolve_entity(AssetFactsRow::COL.asset_key, input.key)?;
            reader.entity(&floor, Floor::reference())?;
            reader.entity(&asset, Asset::reference())?;
            reader
                .relations_from(ContainsAsset::reference(), &floor)
                .map_err(HandlerExecutionDenial::new)?;
            Ok(DeleteDecision {
                floor: reader.mutation_target(&floor)?,
                asset: reader.mutation_target(&asset)?,
            })
        })();
        match result {
            Ok(decision) => Ok(decision),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        _: &DeleteAsset,
        decision: DeleteDecision,
        writer: &mut CandidateWriter<'_, ShopFloorSchema, DeleteAssetBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let floor = writer.projected_entity(&decision.floor)?;
            let asset = writer.projected_entity(&decision.asset)?;
            writer.unlink(ContainsAsset::reference(), &floor, &asset)?;
            writer.delete_entity(Asset::reference(), &asset)
        })();
        match result {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
