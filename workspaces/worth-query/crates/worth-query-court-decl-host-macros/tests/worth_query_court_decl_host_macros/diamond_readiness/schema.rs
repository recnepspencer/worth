//! Panels, and the sheet each one is cut into.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryEdit, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const PANELS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("diamond-readiness.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.diamond-readiness",
    name = "diamond_readiness",
    members(super::program::PanelContribution)
)]
pub struct PanelSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "diamond_readiness", bindings = Codecs,
    members(Owner, Mapping, Panel, Sheet)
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
#[worth_query(entity, aspects(OwnerFacts), reference(PanelSchema, Records))]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(PanelSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(PanelFacts),
    relations(PanelSheet),
    reference(PanelSchema, Records)
)]
pub struct Panel;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(SheetFacts), reference(PanelSchema, Records))]
pub struct Sheet;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(PanelSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(to = Sheet, from = Panel, reference(PanelSchema, Records))]
pub struct PanelSheet;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, read_only)]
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
#[worth_query(bindings = Codecs, aspect = PanelFacts, fragment = Records, entity = Panel)]
pub struct PanelRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub width: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SheetFacts, fragment = Records, entity = Sheet)]
pub struct SheetRow {
    #[worth_query(equality, unique)]
    pub panel: u64,
    pub area: u64,
    pub perimeter: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(PANELS, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in PanelSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(PANELS, idempotency),
        denial: BodyDenial,
    }
}

/// The one panel column an owner may change.
#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Panel, aspect = PanelFacts)]
pub struct PanelWidth {
    #[worth_query(column = PanelRow::COL.width)]
    pub width: FieldEdit<u64>,
}

/// The sheet columns a recut changes.
#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Sheet, aspect = SheetFacts)]
pub struct SheetCut {
    #[worth_query(column = SheetRow::COL.area)]
    pub area: FieldEdit<u64>,
    #[worth_query(column = SheetRow::COL.perimeter)]
    pub perimeter: FieldEdit<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = PanelSchema, root = Panel, namespace = PANELS, member)]
pub struct PanelView {
    #[worth_query(field = PanelRow::COL.id)]
    pub id: u64,
    #[worth_query(field = PanelRow::COL.width)]
    pub width: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = PanelSchema, root = Sheet, namespace = PANELS, member)]
pub struct SheetView {
    #[worth_query(field = SheetRow::COL.panel)]
    pub panel: u64,
    #[worth_query(field = SheetRow::COL.area)]
    pub area: u64,
    #[worth_query(field = SheetRow::COL.perimeter)]
    pub perimeter: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PanelSchema, context = Desktop, namespace = PANELS, member,
    result = PanelView, public = true, root = Panel, scope = PanelRow::COL.id,
    cardinality = ExactlyOne, limits = 8,
)]
pub struct ReadPanel {
    #[worth_query(scope)]
    pub panel: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PanelSchema, context = Desktop, namespace = PANELS, member,
    result = SheetView, public = true, root = Sheet, scope = PanelRow::COL.id,
    root_path(forward(PanelSheet)),
    cardinality = OptionalOne, limits = 8,
)]
pub struct ReadSheet {
    #[worth_query(scope)]
    pub panel: u64,
}
