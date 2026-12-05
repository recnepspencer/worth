use super::super::schema::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::*, WorthManagedIndex, WorthQueryAction, WorthQueryRecord,
    WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::{ordered_index::WorthQueryBox3DF64, primary_graph::*};

pub const OTHER_MODEL: &str = "plate";
pub const OTHER_EDGE: u64 = 201;
pub const REALIZATION: &str = "successor";

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(RealizationFacts),
    relations(RealizationModels),
    reference(SpatialSchema, Records)
)]
pub struct Realization;

#[derive(WorthQueryRelation)]
#[worth_query(to = Model, from = Realization, reference(SpatialSchema, Records))]
pub struct RealizationModels;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = RealizationFacts, fragment = Records, entity = Realization)]
pub struct RealizationRow {
    #[worth_query(equality, unique, read_only)]
    pub name: String,
    pub body_kind: Option<String>,
}

#[derive(WorthManagedIndex)]
#[worth_index(
    schema = SpatialSchema, record = Edge, source = ReadEdgesBinding,
    probe = WorthQueryBox3DF64,
    kind = box_3d_closed(
        (EdgeView::min_x(), EdgeView::min_y(), EdgeView::min_z()),
        (EdgeView::max_x(), EdgeView::max_y(), EdgeView::max_z()),
    ),
    namespace = "spatial.dx.realization_bounds", version = 1,
)]
pub struct RealizationBounds;

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    input = SetRealizationInput, operation = SetRealizationOp, binding = SetRealizationBinding,
    delivery = RealizationSet, body, program, reads(Realization)
)]
pub struct SetRealization {
    #[worth_query(scope = RealizationRow::COL.name)]
    pub name: String,
    pub body_kind: Option<String>,
}

pub fn set_realization_operation(
) -> ApplicationOperationDefinition<SpatialSchema, SetRealizationOp, SetRealization> {
    SetRealizationOp::reference()
        .typed_body()
        .assign_optional_input(
            RealizationRow::COL.body_kind,
            SetRealization::body_kind_input(),
        )
        .finish_pure_definition()
        .unwrap()
}

pub fn seed_realization(
    graph: &mut WorthQueryPrimaryGraphBootstrap<SpatialSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let key = |name: &str| WorthQueryApplicationEntityKey::new(name.to_owned()).unwrap();
    let realization_key = || WorthQueryApplicationEntityKey::new(REALIZATION.to_owned()).unwrap();
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Model::reference(), key(OTHER_MODEL))
            .field(ModelRow::COL.model_id, OTHER_MODEL.to_owned()),
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Realization::reference(), realization_key())
            .field(RealizationRow::COL.name, REALIZATION.to_owned())
            .field(RealizationRow::COL.body_kind, "solid".to_owned()),
    )?;
    for model in [MODEL, OTHER_MODEL] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            RealizationModels::reference(),
            format!("realization-model-{model}"),
            realization_key(),
            key(model),
        ))?;
    }
    Ok(())
}
