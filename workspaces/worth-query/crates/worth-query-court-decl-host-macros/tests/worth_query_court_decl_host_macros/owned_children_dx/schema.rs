//! Sketches own elements, elements own marks and keep labels, and an extrude
//! uses an element.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryAction,
    WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const SKETCH: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("owned-children.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.owned-children.dx",
    name = "owned_children_dx",
    members(super::program::SketchContribution)
)]
pub struct SketchSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "owned_children_dx",
    bindings = Codecs,
    members(Owner, Mapping, Sketch, Element, Mark, Label, Extrude)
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
#[worth_query(entity, aspects(OwnerFacts), reference(SketchSchema, Records))]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(SketchSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(SketchFacts), reference(SketchSchema, Records))]
pub struct Sketch;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ElementFacts),
    relations(ElementOf),
    reference(SketchSchema, Records)
)]
pub struct Element;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MarkFacts),
    relations(MarkOf, Pins),
    reference(SketchSchema, Records)
)]
pub struct Mark;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(LabelFacts),
    relations(LabelOf),
    reference(SketchSchema, Records)
)]
pub struct Label;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ExtrudeFacts),
    relations(Uses),
    reference(SketchSchema, Records)
)]
pub struct Extrude;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(SketchSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(
    from = Element,
    to = Sketch,
    reference(SketchSchema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = ElementRow::COL.element_key, cascade_delete = true)
)]
pub struct ElementOf;

#[derive(WorthQueryRelation)]
#[worth_query(
    from = Mark,
    to = Element,
    reference(SketchSchema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = MarkRow::COL.mark_key, cascade_delete = true)
)]
pub struct MarkOf;

/// Owned without a cascade: an element keeps its labels or is not deleted.
#[derive(WorthQueryRelation)]
#[worth_query(
    from = Label,
    to = Element,
    reference(SketchSchema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = LabelRow::COL.label_key, cascade_delete = false)
)]
pub struct LabelOf;

/// A restricting edge wholly inside one sketch's closure.
#[derive(WorthQueryRelation)]
#[worth_query(
    from = Mark,
    to = Element,
    reference(SketchSchema, Records),
    deletion = ApplicationRelationDeletionPolicy::RejectDeleteWithLiveRelations
)]
pub struct Pins;

/// A restricting edge from outside every sketch.
#[derive(WorthQueryRelation)]
#[worth_query(
    from = Extrude,
    to = Element,
    reference(SketchSchema, Records),
    deletion = ApplicationRelationDeletionPolicy::RejectDeleteWithLiveRelations
)]
pub struct Uses;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, read_only)]
    pub owner_id: u64,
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
#[worth_query(
    bindings = Codecs,
    aspect = SketchFacts,
    fragment = Records,
    entity = Sketch,
    legacy_aliases
)]
pub struct SketchRow {
    #[worth_query(equality, unique, read_only)]
    pub sketch_id: u64,
    pub stamp: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(
    bindings = Codecs,
    aspect = ElementFacts,
    fragment = Records,
    entity = Element,
    legacy_aliases
)]
pub struct ElementRow {
    #[worth_query(equality)]
    pub element_key: String,
    pub note: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MarkFacts, fragment = Records, entity = Mark)]
pub struct MarkRow {
    #[worth_query(equality)]
    pub mark_key: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = LabelFacts, fragment = Records, entity = Label)]
pub struct LabelRow {
    #[worth_query(equality)]
    pub label_key: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ExtrudeFacts, fragment = Records, entity = Extrude)]
pub struct ExtrudeRow {
    #[worth_query(equality, unique, read_only)]
    pub extrude_id: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(SKETCH, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in SketchSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.owner_id,
    }
    context pub Desk {
        idempotency: u64 = worth_query_identity!(SKETCH, idempotency),
        denial: BodyDenial,
    }
}

/// What one sketch edit does. The handler decides through the owned reader.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Verb {
    /// Create every named element, each with one pinned mark when asked.
    Add {
        keys: Vec<String>,
        marked: bool,
    },
    Rename {
        from: String,
        to: String,
    },
    Move {
        key: String,
        sketch: u64,
    },
    Annotate {
        key: String,
    },
    /// Give an element one label.
    Label {
        key: String,
        label: String,
    },
    /// Delete one label and its edge.
    Unlabel {
        key: String,
        label: String,
    },
    /// Delete one element and its edge, leaving its labels to its owner law.
    DeleteElement {
        key: String,
    },
    /// Point the seeded extrude at an element.
    Use {
        key: String,
    },
    /// Stamp the sketch and read no child.
    Stamp,
    /// Look one key up, then stamp the sketch.
    Lookup {
        key: String,
    },
    /// List every child, then stamp the sketch.
    List,
    /// Count live elements, marks and labels holding each key, then stamp the
    /// sketch.
    Census {
        keys: Vec<String>,
    },
    DeleteSketch,
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desk, namespace = SKETCH, member,
    input = EditSketchInput, operation = EditSketchOp, binding = EditSketchBinding,
    delivery = SketchEdited, result = UnitApplicationValueBinding,
    decision = super::handler::Edit, program, principal_only,
    access(
        read_entities: [Sketch, Element, Mark, Label, Extrude];
        read_fields: [
            SketchRow::COL.sketch_id, SketchRow::COL.stamp, ElementRow::COL.element_key,
            ElementRow::COL.note, MarkRow::COL.mark_key, LabelRow::COL.label_key,
            ExtrudeRow::COL.extrude_id
        ];
        read_relations: [ElementOf, MarkOf, LabelOf, Pins, Uses];
        writes: [
            SketchRow::COL.stamp, ElementRow::COL.element_key, ElementRow::COL.note,
            MarkRow::COL.mark_key, LabelRow::COL.label_key
        ];
        creates: [Element, Mark, Label];
        deletes: [Sketch, Element, Mark, Label];
        links: [ElementOf, MarkOf, LabelOf, Pins, Uses];
        unlinks: [ElementOf, MarkOf, LabelOf, Pins];
    )
)]
pub struct EditSketch {
    #[worth_query(scope = SketchRow::COL.sketch_id)]
    pub sketch: u64,
    pub verb: Verb,
}

impl OperationWrites<EditSketchOp> for ElementKey {}
impl OperationWrites<EditSketchOp> for Note {}
impl OperationWrites<EditSketchOp> for Stamp {}
