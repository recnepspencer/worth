//! Parts an owner sizes, and the footprint derived from each.
use super::frame_dependency::{ChildFrame, Frame, FrameRowBinding, PlacedOn, PlacementFrame};
use super::settled_gauge::{Gauge, UsesGauge};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryEdit, WorthQueryOneOf, WorthQueryRecord, WorthQueryRelation, WorthQueryRow,
    WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const PARTS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("causal-merge.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.causal-merge.dx",
    name = "causal_merge_dx",
    members(super::program::PartContribution)
)]
pub struct PartSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "causal_merge_dx", bindings = Codecs,
    members(Owner, Mapping, Part, Footprint, Frame, Gauge)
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
#[worth_query(entity, aspects(OwnerFacts), reference(PartSchema, Records))]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(PartSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(PartFacts),
    relations(
        PartFootprint,
        ChildFrame,
        PlacedOn,
        UsesGauge,
        super::spatial_settlement_court::index::ItemMembership
    ),
    reference(PartSchema, Records)
)]
pub struct Part;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity, aspects(FootprintFacts, Option<Exclusive<MeasureOutcomeCases>>),
    reference(PartSchema, Records)
)]
pub struct Footprint;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(PartSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(to = Footprint, from = Part, reference(PartSchema, Records))]
pub struct PartFootprint;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = PartFacts, fragment = Records, entity = Part)]
pub struct PartRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub width: u64,
    pub depth: u64,
    #[worth_query(equality, unique)]
    pub material: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = FootprintFacts, fragment = Records, entity = Footprint)]
pub struct FootprintRow {
    #[worth_query(equality, unique)]
    pub part: u64,
    pub area: u64,
    pub label: String,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, WorthQueryOneOf)]
#[worth_query(bindings = Codecs, fragment = Records, entity = Footprint)]
pub enum MeasureOutcome {
    Ready { area: u64 },
    Failed { code: u64 },
    NeedsChoice { alternatives: u64 },
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(PARTS, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in PartSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(PARTS, idempotency),
        denial: BodyDenial,
    }
}

/// The part columns an owner changes.
#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Part, aspect = PartFacts)]
pub struct PartSize {
    #[worth_query(column = PartRow::COL.width)]
    pub width: FieldEdit<u64>,
    #[worth_query(column = PartRow::COL.depth)]
    pub depth: FieldEdit<u64>,
}

/// The footprint column a measure changes.
#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Footprint, aspect = FootprintFacts)]
pub struct FootprintArea {
    #[worth_query(column = FootprintRow::COL.area)]
    pub area: FieldEdit<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Part, namespace = PARTS, member)]
pub struct PartView {
    #[worth_query(field = PartRow::COL.id)]
    pub id: u64,
    #[worth_query(field = PartRow::COL.width)]
    pub width: u64,
    #[worth_query(field = PartRow::COL.depth)]
    pub depth: u64,
    #[worth_query(relation = PlacedOn, nested = FrameRowBinding)]
    pub frames: Vec<PlacementFrame>,
}

impl PartView {
    pub fn area(&self) -> u64 {
        self.width * self.depth
            + self
                .frames
                .iter()
                .map(|frame| frame.owner.width)
                .sum::<u64>()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Footprint, namespace = PARTS, member)]
pub struct FootprintView {
    #[worth_query(field = FootprintRow::COL.part)]
    pub part: u64,
    #[worth_query(field = FootprintRow::COL.area)]
    pub area: u64,
    #[worth_query(one_of = MeasureOutcomeCases)]
    pub outcome: Option<MeasureOutcome>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = PartView, public = true, root = Part, scope = PartRow::COL.id,
    cardinality = ExactlyOne, limits = 8, live = whole_result,
)]
pub struct ReadPart {
    #[worth_query(scope)]
    pub part: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = FootprintView, public = true, root = Footprint, scope = PartRow::COL.id,
    root_path(forward(PartFootprint)),
    cardinality = OptionalOne, limits = 8, live = whole_result,
)]
pub struct ReadFootprint {
    #[worth_query(scope)]
    pub part: u64,
}
