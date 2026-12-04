//! Create, update, and delete mutations for the Hard DX Shop Floor + Daymark courts.
use super::schema::*;
use worth_foundational::facade::WorthValue;
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_mutation_binding,
    worth_query_operation, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, WorthValue)]
pub struct AssetSpec {
    pub key: u64,
    pub title: String,
    pub start_min: i64,
    pub end_min: i64,
    pub min: [i64; 3],
    pub max: [i64; 3],
    pub fmin_bits: [u64; 2],
    pub fmax_bits: [u64; 2],
}

impl AssetSpec {
    pub fn i64_only(
        key: u64,
        title: impl Into<String>,
        interval: (i64, i64),
        min: [i64; 3],
        max: [i64; 3],
    ) -> Self {
        Self {
            key,
            title: title.into(),
            start_min: interval.0,
            end_min: interval.1,
            min,
            max,
            fmin_bits: [
                CanonicalF64::from_f64(min[0] as f64).0,
                CanonicalF64::from_f64(min[1] as f64).0,
            ],
            fmax_bits: [
                CanonicalF64::from_f64(max[0] as f64).0,
                CanonicalF64::from_f64(max[1] as f64).0,
            ],
        }
    }
}

#[derive(Clone, Debug, WorthValue)]
pub struct CreateAsset {
    pub floor: String,
    pub spec: AssetSpec,
}
worth_query_structured_value_binding!(pub CreateAssetInput for CreateAsset {
    identity: "hard_dx.shop.create_input.v1",
    capture_input: true
});
worth_query_operation!(pub CreateAssetOp for ShopFloorSchema, input CreateAssetInput;
    access {
        read_entities: [Floor];
        read_fields: [FloorFactsRow::COL.floor_id];
        writes: [
            AssetFactsRow::COL.asset_key,
            AssetFactsRow::COL.title,
            AssetFactsRow::COL.start_min,
            AssetFactsRow::COL.end_min,
            AssetFactsRow::COL.min_x,
            AssetFactsRow::COL.min_y,
            AssetFactsRow::COL.min_z,
            AssetFactsRow::COL.max_x,
            AssetFactsRow::COL.max_y,
            AssetFactsRow::COL.max_z,
            AssetFactsRow::COL.fmin_x,
            AssetFactsRow::COL.fmin_y,
            AssetFactsRow::COL.fmax_x,
            AssetFactsRow::COL.fmax_y
        ];
        creates: [Asset];
        links: [ContainsAsset];
    }
);
fn create_scope(input: &CreateAsset) -> String {
    input.floor.clone()
}
worth_query_mutation_binding!(pub CreateAssetBinding for CreateAsset, schema ShopFloorSchema, context ShopContext,
    identity "hard_dx.shop.create_binding.v1", input CreateAssetInput,
    operation CreateAssetOp, result BodyResultBinding,
    decision WorthQueryInvariantMutationTarget<ShopFloorSchema, Floor>,
    handler identity "hard_dx.shop.create_handler.v1", program required,
    outputs NoApplicationMutationOutputs,
    scope FloorFactsRow::COL.floor_id, value create_scope,
);
pub struct CreateAssetHandler;
impl OperationHandler<ShopFloorSchema, CreateAssetBinding> for CreateAssetHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[])
    }
    fn decide(
        &self,
        input: &CreateAsset,
        reader: &mut DecisionReader<'_, '_, '_, ShopFloorSchema, CreateAssetBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<ShopFloorSchema, Floor>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        let result = reader
            .resolve_entity(FloorFactsRow::COL.floor_id, input.floor.clone())
            .and_then(|fl| {
                reader.entity(&fl, Floor::reference())?;
                reader.mutation_target(&fl)
            });
        match result {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &CreateAsset,
        fl_target: WorthQueryInvariantMutationTarget<ShopFloorSchema, Floor>,
        writer: &mut CandidateWriter<'_, ShopFloorSchema, CreateAssetBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let fl = writer.projected_entity(&fl_target)?;
            let key =
                WorthQueryApplicationEntityKey::new(format!("asset-{}", input.spec.key)).unwrap();
            let asset = writer.create_entity_in_context(&fl, Asset::reference(), key)?;
            let s = &input.spec;
            writer.initialize_field(&asset, AssetFactsRow::COL.asset_key, s.key)?;
            writer.initialize_field(&asset, AssetFactsRow::COL.title, s.title.clone())?;
            writer.initialize_field(&asset, AssetFactsRow::COL.start_min, s.start_min)?;
            writer.initialize_field(&asset, AssetFactsRow::COL.end_min, s.end_min)?;
            writer.initialize_field(&asset, AssetFactsRow::COL.min_x, s.min[0])?;
            writer.initialize_field(&asset, AssetFactsRow::COL.min_y, s.min[1])?;
            writer.initialize_field(&asset, AssetFactsRow::COL.min_z, s.min[2])?;
            writer.initialize_field(&asset, AssetFactsRow::COL.max_x, s.max[0])?;
            writer.initialize_field(&asset, AssetFactsRow::COL.max_y, s.max[1])?;
            writer.initialize_field(&asset, AssetFactsRow::COL.max_z, s.max[2])?;
            writer.initialize_field(
                &asset,
                AssetFactsRow::COL.fmin_x,
                CanonicalF64(s.fmin_bits[0]),
            )?;
            writer.initialize_field(
                &asset,
                AssetFactsRow::COL.fmin_y,
                CanonicalF64(s.fmin_bits[1]),
            )?;
            writer.initialize_field(
                &asset,
                AssetFactsRow::COL.fmax_x,
                CanonicalF64(s.fmax_bits[0]),
            )?;
            writer.initialize_field(
                &asset,
                AssetFactsRow::COL.fmax_y,
                CanonicalF64(s.fmax_bits[1]),
            )?;
            writer.link(
                ContainsAsset::reference(),
                format!("contains-{}", input.spec.key),
                &fl,
                &asset,
            )
        })();
        match result {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

#[derive(Clone, Debug, WorthValue)]
pub struct UpdateAsset {
    pub key: u64,
    pub spec: AssetSpec,
}
worth_query_structured_value_binding!(pub UpdateAssetInput for UpdateAsset {
    identity: "hard_dx.shop.update_input.v1",
    capture_input: true
});
worth_query_operation!(pub UpdateAssetOp for ShopFloorSchema, input UpdateAssetInput;
    access {
        read_entities: [Asset];
        read_fields: [
            AssetFactsRow::COL.asset_key,
            AssetFactsRow::COL.title,
            AssetFactsRow::COL.start_min,
            AssetFactsRow::COL.end_min,
            AssetFactsRow::COL.min_x,
            AssetFactsRow::COL.min_y,
            AssetFactsRow::COL.min_z,
            AssetFactsRow::COL.max_x,
            AssetFactsRow::COL.max_y,
            AssetFactsRow::COL.max_z,
            AssetFactsRow::COL.fmin_x,
            AssetFactsRow::COL.fmin_y,
            AssetFactsRow::COL.fmax_x,
            AssetFactsRow::COL.fmax_y
        ];
        writes: [
            AssetFactsRow::COL.title,
            AssetFactsRow::COL.start_min,
            AssetFactsRow::COL.end_min,
            AssetFactsRow::COL.min_x,
            AssetFactsRow::COL.min_y,
            AssetFactsRow::COL.min_z,
            AssetFactsRow::COL.max_x,
            AssetFactsRow::COL.max_y,
            AssetFactsRow::COL.max_z,
            AssetFactsRow::COL.fmin_x,
            AssetFactsRow::COL.fmin_y,
            AssetFactsRow::COL.fmax_x,
            AssetFactsRow::COL.fmax_y
        ];
    }
);
fn update_scope(input: &UpdateAsset) -> u64 {
    input.key
}
worth_query_mutation_binding!(pub UpdateAssetBinding for UpdateAsset, schema ShopFloorSchema, context ShopContext,
    identity "hard_dx.shop.update_binding.v1", input UpdateAssetInput,
    operation UpdateAssetOp, result BodyResultBinding,
    decision WorthQueryInvariantMutationTarget<ShopFloorSchema, Asset>,
    handler identity "hard_dx.shop.update_handler.v1", program required,
    outputs NoApplicationMutationOutputs,
    scope AssetFactsRow::COL.asset_key, value update_scope,
);
pub struct UpdateAssetHandler;

thread_local! {
    static UPDATE_RACE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `competitor` inside the next update decided on this thread, after its
/// target's pre-images were observed and before its candidate commits.
pub fn race_next_update_on_this_thread(competitor: impl FnOnce() + 'static) {
    UPDATE_RACE.with(|race| *race.borrow_mut() = Some(Box::new(competitor)));
}

fn run_update_race_hook() {
    if let Some(competitor) = UPDATE_RACE.with(|race| race.borrow_mut().take()) {
        competitor();
    }
}
impl OperationHandler<ShopFloorSchema, UpdateAssetBinding> for UpdateAssetHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[])
    }
    fn decide(
        &self,
        input: &UpdateAsset,
        reader: &mut DecisionReader<'_, '_, '_, ShopFloorSchema, UpdateAssetBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<ShopFloorSchema, Asset>,
        HandlerFailure<WorthQueryOperationBodyDenial>,
    > {
        // No discarded reads: `write_target` observes the pre-image of every
        // field this operation declares both readable and writable.
        let result = reader
            .resolve_entity(AssetFactsRow::COL.asset_key, input.key)
            .and_then(|a| {
                reader.entity(&a, Asset::reference())?;
                reader.write_target(&a)
            });
        run_update_race_hook();
        match result {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &UpdateAsset,
        target: WorthQueryInvariantMutationTarget<ShopFloorSchema, Asset>,
        writer: &mut CandidateWriter<'_, ShopFloorSchema, UpdateAssetBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let result = (|| {
            let asset = writer.projected_entity(&target)?;
            let s = &input.spec;
            writer.write_field(&asset, AssetFactsRow::COL.title, s.title.clone())?;
            writer.write_field(&asset, AssetFactsRow::COL.start_min, s.start_min)?;
            writer.write_field(&asset, AssetFactsRow::COL.end_min, s.end_min)?;
            writer.write_field(&asset, AssetFactsRow::COL.min_x, s.min[0])?;
            writer.write_field(&asset, AssetFactsRow::COL.min_y, s.min[1])?;
            writer.write_field(&asset, AssetFactsRow::COL.min_z, s.min[2])?;
            writer.write_field(&asset, AssetFactsRow::COL.max_x, s.max[0])?;
            writer.write_field(&asset, AssetFactsRow::COL.max_y, s.max[1])?;
            writer.write_field(&asset, AssetFactsRow::COL.max_z, s.max[2])?;
            writer.write_field(
                &asset,
                AssetFactsRow::COL.fmin_x,
                CanonicalF64(s.fmin_bits[0]),
            )?;
            writer.write_field(
                &asset,
                AssetFactsRow::COL.fmin_y,
                CanonicalF64(s.fmin_bits[1]),
            )?;
            writer.write_field(
                &asset,
                AssetFactsRow::COL.fmax_x,
                CanonicalF64(s.fmax_bits[0]),
            )?;
            writer.write_field(
                &asset,
                AssetFactsRow::COL.fmax_y,
                CanonicalF64(s.fmax_bits[1]),
            )
        })();
        match result {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

mod delete;
pub use delete::*;

mod update_permissions;
