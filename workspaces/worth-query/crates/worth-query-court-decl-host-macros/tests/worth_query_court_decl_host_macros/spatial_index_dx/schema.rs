//! A CAD-shaped model of straight and curved edges, indexed two ways: a custom
//! domain that keeps curved edges reachable, and the stock closed 3D box.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_query::ApplicationManagedIndexBinding,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthManagedIndex,
    WorthQuery, WorthQueryAction, WorthQueryRecord, WorthQueryRelation, WorthQueryRow,
    WorthQuerySchema,
};
use worth_query_host::facade::{
    ordered_index::{
        read_ordered_field, WorthQueryBox3DEnvelope, WorthQueryBox3DF64,
        WorthQueryManagedIndexRangeFold, WorthQuerySpatialBox3D,
    },
    primary_graph::{
        WorthQueryManagedIndexControl, WorthQueryManagedIndexProviderStop,
        WorthQueryManagedIndexSourceRow, WorthQueryOperationBodyDenial,
    },
};

pub const MODEL: &str = "bracket";
pub const SPATIAL: ApplicationIdentityNamespace = worth_query_identity_namespace!("spatial.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.spatial.dx",
    name = "spatial_dx",
    members(super::program::SpatialContribution)
)]
pub struct SpatialSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "spatial_dx",
    bindings = Codecs,
    members(Owner, Mapping, Model, Edge)
)]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(OwnerFacts), reference(SpatialSchema, Records))]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(SpatialSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ModelFacts),
    relations(ModelEdges),
    reference(SpatialSchema, Records)
)]
pub struct Model;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(EdgeFacts), reference(SpatialSchema, Records))]
pub struct Edge;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(SpatialSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(to = Edge, from = Model, reference(SpatialSchema, Records))]
pub struct ModelEdges;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner, legacy_aliases)]
pub struct OwnerRow {
    #[worth_query(equality, read_only)]
    pub owner_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping, legacy_aliases)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ModelFacts, fragment = Records, entity = Model, legacy_aliases)]
pub struct ModelRow {
    #[worth_query(equality, unique, read_only)]
    pub model_id: String,
    pub surveyed: Option<u64>,
}

/// A straight edge runs corner to corner of its box. An edge with a `radius`
/// is curved: it stays within that distance of its first corner.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = EdgeFacts, fragment = Records, entity = Edge, legacy_aliases)]
pub struct EdgeRow {
    #[worth_query(equality, unique, read_only)]
    pub edge_id: u64,
    pub min_x: CanonicalF64,
    pub min_y: CanonicalF64,
    pub min_z: CanonicalF64,
    pub max_x: CanonicalF64,
    pub max_y: CanonicalF64,
    pub max_z: CanonicalF64,
    pub radius: Option<CanonicalF64>,
}

worth_query_structured_value_binding!(pub UnitResult for () { identity: worth_query_identity!(SPATIAL, result) });
worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(SPATIAL, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in SpatialSchema, mapping Mapping => Owner {
        identity: MappingFacts::external_identity(),
        status: MappingFacts::mapping_status(),
        target: MappingOwner,
        principal: OwnerId = OwnerFacts::owner_id(),
    }
    context pub Studio {
        idempotency: u64 = worth_query_identity!(SPATIAL, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SpatialSchema, root = Edge, namespace = SPATIAL, member)]
pub struct EdgeView {
    #[worth_query(field = EdgeId)]
    pub id: u64,
    #[worth_query(field = MinX)]
    pub min_x: CanonicalF64,
    #[worth_query(field = MinY)]
    pub min_y: CanonicalF64,
    #[worth_query(field = MinZ)]
    pub min_z: CanonicalF64,
    #[worth_query(field = MaxX)]
    pub max_x: CanonicalF64,
    #[worth_query(field = MaxY)]
    pub max_y: CanonicalF64,
    #[worth_query(field = MaxZ)]
    pub max_z: CanonicalF64,
    #[worth_query(field = Radius)]
    pub radius: Option<CanonicalF64>,
}

/// Every edge of a model: the Source of both indexes.
#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    result = EdgeView, root = Edge, scope = ModelId, root_path(ModelEdges),
    order_by(EdgeView::id(), Ascending), limits = 4096,
)]
pub struct ReadEdges {
    #[worth_query(scope)]
    pub model: String,
}

/// Ordered by edge id; its provider is a runtime value the Home supplies.
#[derive(WorthManagedIndex)]
#[worth_index(
    schema = SpatialSchema, record = Edge, source = ReadEdgesBinding,
    probe = WorthQueryBox3DF64, namespace = "spatial.dx.edge_boxes", version = 1,
    summary = WorthQuerySpatialBox3D,
)]
pub struct EdgeBoxes;

pub type EdgeStop<D> = WorthQueryManagedIndexProviderStop<D>;

impl WorthQueryManagedIndexRangeFold<SpatialSchema> for EdgeBoxes {
    type Key = u64;

    fn compare_key(
        row: WorthQueryManagedIndexSourceRow<'_, SpatialSchema, Self>,
        key: &u64,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<std::cmp::Ordering, EdgeStop<std::convert::Infallible>> {
        Ok(read_ordered_field(&row, EdgeView::id(), control)?.cmp(key))
    }
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    scope = ModelId, managed_index = EdgeBoxes, lanes = OneShot,
    order_by(EdgeView::id(), Ascending), limits = 4096,
)]
pub struct FindEdges {
    #[worth_query(scope)]
    pub model: String,
    #[worth_query(probe)]
    pub region: WorthQueryBox3DF64,
}

/// The stock closed box over both corners, refined to the straight edge itself.
#[derive(WorthManagedIndex)]
#[worth_index(
    schema = SpatialSchema, record = Edge, source = ReadEdgesBinding,
    probe = WorthQueryBox3DF64,
    kind = box_3d_closed(
        (EdgeView::min_x(), EdgeView::min_y(), EdgeView::min_z()),
        (EdgeView::max_x(), EdgeView::max_y(), EdgeView::max_z()),
    ),
    namespace = "spatial.dx.edge_bounds", version = 1,
    refinement = Some(super::exact::refine_straight),
    summary = WorthQueryBox3DEnvelope<CanonicalF64>,
)]
pub struct EdgeBounds;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    scope = ModelId, managed_index = EdgeBounds, lanes = OneShotAndLive,
    order_by(EdgeView::id(), Ascending), limits = 4096,
)]
pub struct FindBounds {
    #[worth_query(scope)]
    pub model: String,
    #[worth_query(probe)]
    pub region: WorthQueryBox3DF64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    scope = ModelId, managed_index = EdgeBounds, managed_index_refined, lanes = OneShot,
    order_by(EdgeView::id(), Ascending), limits = 4096,
)]
pub struct FindStraight {
    #[worth_query(scope)]
    pub model: String,
    #[worth_query(probe)]
    pub region: WorthQueryBox3DF64,
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    input = AddEdgeInput, operation = AddEdgeOp, binding = AddEdgeBinding, delivery = EdgeAdded,
    body, program, reads(Model), creates(Edge), links(ModelEdges)
)]
pub struct AddEdge {
    #[worth_query(scope = ModelId)]
    pub model: String,
    pub id: u64,
    pub min_x: CanonicalF64,
    pub min_y: CanonicalF64,
    pub min_z: CanonicalF64,
    pub max_x: CanonicalF64,
    pub max_y: CanonicalF64,
    pub max_z: CanonicalF64,
    pub radius: Option<CanonicalF64>,
}

/// Straightens an edge (`None`) or curves it.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    input = CurveEdgeInput, operation = CurveEdgeOp, binding = CurveEdgeBinding,
    delivery = EdgeCurved, body, program, reads(Edge)
)]
pub struct CurveEdge {
    #[worth_query(scope = EdgeId)]
    pub id: u64,
    pub radius: Option<CanonicalF64>,
}

pub fn add_edge_operation() -> ApplicationOperationDefinition<SpatialSchema, AddEdgeOp, AddEdge> {
    AddEdgeOp::reference()
        .typed_body()
        .in_scope(Model::reference())
        .create_in_scope(Edge::reference(), "edge")
        .initialize_input(EdgeFacts::edge_id(), AddEdge::id_input())
        .initialize_input(EdgeFacts::min_x(), AddEdge::min_x_input())
        .initialize_input(EdgeFacts::min_y(), AddEdge::min_y_input())
        .initialize_input(EdgeFacts::min_z(), AddEdge::min_z_input())
        .initialize_input(EdgeFacts::max_x(), AddEdge::max_x_input())
        .initialize_input(EdgeFacts::max_y(), AddEdge::max_y_input())
        .initialize_input(EdgeFacts::max_z(), AddEdge::max_z_input())
        .initialize_optional_input(EdgeFacts::radius(), AddEdge::radius_input())
        .link_from_scope(ModelEdges::reference(), "model-edge")
        .finish_pure_definition()
        .expect("add edge body admits")
}

pub fn curve_edge_operation(
) -> ApplicationOperationDefinition<SpatialSchema, CurveEdgeOp, CurveEdge> {
    CurveEdgeOp::reference()
        .typed_body()
        .assign_optional_input(EdgeFacts::radius(), CurveEdge::radius_input())
        .finish_pure_definition()
        .expect("curve edge body admits")
}

pub const EDGE_BOXES: &str = EdgeBoxes::PROVIDER;

/// Folds the model's edges inside the decision, then stamps the model.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    input = SurveyModelInput, operation = SurveyModelOp, binding = SurveyModelBinding,
    delivery = ModelSurveyed, result = UnitApplicationValueBinding,
    decision = worth_query_host::facade::primary_graph::WorthQueryInvariantMutationTarget<SpatialSchema, Model>,
    program, principal_only,
    access(
        read_entities: [Model, Edge];
        read_fields: [
            ModelFacts::model_id(), ModelFacts::surveyed(), EdgeFacts::edge_id(), EdgeFacts::min_x(), EdgeFacts::min_y(),
            EdgeFacts::min_z(), EdgeFacts::max_x(), EdgeFacts::max_y(), EdgeFacts::max_z(),
            EdgeFacts::radius()
        ];
        writes: [ModelFacts::surveyed()];
    )
)]
pub struct SurveyModel {
    #[worth_query(scope = ModelId)]
    pub model: String,
    /// The edge ids the range fold keeps: `first..=last`.
    pub first: u64,
    pub last: u64,
}

impl OperationWrites<SurveyModelOp> for Surveyed {}
