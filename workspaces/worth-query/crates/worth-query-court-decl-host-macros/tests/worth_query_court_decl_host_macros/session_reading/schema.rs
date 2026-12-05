//! Bodies with faces, the bodies they touch, and one operation editing them.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryAction,
    WorthQueryDerivedRelation, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryApplicationEntityKey, WorthQueryInvariantMutationTarget as Target,
    WorthQueryOperationBodyDenial,
};

pub const BODIES: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("session-reading.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.session-reading",
    name = "session_reading",
    members(super::program::BodyContribution)
)]
pub struct BodySchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "session_reading", bindings = Codecs, members(Owner, Mapping, Body, Face)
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
#[worth_query(
    entity,
    aspects(OwnerFacts),
    relations(CatalogGrant),
    reference(BodySchema, Records)
)]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(BodySchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(BodyFacts),
    relations(BodyFace, Touches, NextBody, PreviousBodyEvent, RetiresTouch),
    reference(BodySchema, Records)
)]
pub struct Body;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(FaceFacts),
    relations(GroupedWith),
    reference(BodySchema, Records)
)]
pub struct Face;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(BodySchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Owner, reference(BodySchema, Records))]
pub struct CatalogGrant;

#[derive(WorthQueryRelation)]
#[worth_query(to = Face, from = Body, reference(BodySchema, Records))]
pub struct BodyFace;

#[derive(WorthQueryRelation)]
#[worth_query(to = Body, from = Body, reference(BodySchema, Records))]
pub struct Touches;

#[derive(WorthQueryRelation)]
#[worth_query(to = Body, from = Body, reference(BodySchema, Records), orbit)]
pub struct NextBody;

#[derive(WorthQueryRelation)]
#[worth_query(to = Body, from = Body, reference(BodySchema, Records), acyclic,
    cardinality = ApplicationRelationCardinality::new(None, Some(1), None, None, None, None))]
pub struct PreviousBodyEvent;

#[derive(WorthQueryRelation)]
#[worth_query(to = Body, from = Body, reference(BodySchema, Records))]
pub struct RetiresTouch;

#[derive(WorthQueryRelation)]
#[worth_query(to = Face, from = Face, reference(BodySchema, Records))]
pub struct GroupedWith;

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
#[worth_query(
    bindings = Codecs, aspect = BodyFacts, fragment = Records, entity = Body
)]
pub struct BodyRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub size: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = FaceFacts, fragment = Records, entity = Face)]
pub struct FaceRow {
    #[worth_query(equality, unique)]
    pub code: u64,
    pub area: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(BODIES, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in BodySchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desk {
        idempotency: u64 = worth_query_identity!(BODIES, idempotency),
        denial: BodyDenial,
    }
}

/// The other bodies a body touches.
#[derive(WorthQueryDerivedRelation)]
#[worth_query(
    schema = BodySchema, id = "BodyNeighbours", from = Body, to = Body, recipe = neighbours
)]
pub struct Neighbours;

fn neighbours() -> ApplicationDerivedRelation<BodySchema, Body, Body> {
    ApplicationDerivedRelation::relation(Touches::reference()).without_self_edges()
}

/// Bodies joined by touching.
pub struct Clusters;
impl Clusters {
    pub fn reference() -> ApplicationComponentSetRef<BodySchema, Self, Body> {
        ApplicationComponentSetRef::new("BodyClusters", Body::reference())
    }
    pub fn definition() -> ApplicationComponentSetDefinition<BodySchema, Self, Body> {
        ApplicationComponentSetDefinition::new(Self::reference()).coupled_by(Touches::reference())
    }
}

/// Face groups have their own coupling, independent of which bodies touch.
pub struct Groups;
impl Groups {
    pub fn reference() -> ApplicationComponentSetRef<BodySchema, Self, Face> {
        ApplicationComponentSetRef::new("FaceGroups", Face::reference())
    }
    pub fn definition() -> ApplicationComponentSetDefinition<BodySchema, Self, Face> {
        ApplicationComponentSetDefinition::new(Self::reference())
            .coupled_by(GroupedWith::reference())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Verb {
    Resize(u64),
    AddFace { code: u64, area: u64 },
    Touch(u64),
    StopTouching(u64),
    SplitOrbit(u64),
    RetireTouch(u64),
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BodySchema, context = Desk, namespace = BODIES, member,
    input = EditInput, operation = EditOp, binding = EditBinding,
    delivery = BodyEdited, result = UnitApplicationValueBinding,
    decision = EditTargets, program, principal_only,
    access(
        read_entities: [Body];
        read_relations: [Touches, NextBody];
        read_fields: [BodyRow::COL.id, BodyRow::COL.size];
        writes: [BodyRow::COL.size, FaceRow::COL.code, FaceRow::COL.area];
        creates: [Face];
        links: [BodyFace, Touches, NextBody, RetiresTouch];
        unlinks: [Touches, NextBody];
    )
)]
pub struct Edit {
    #[worth_query(scope = BodyRow::COL.id)]
    pub body: u64,
    pub verb: Verb,
}

pub struct EditTargets {
    body: Target<BodySchema, Body>,
    other: Option<Target<BodySchema, Body>>,
}

pub struct BodyEditor;

fn execution(
    cause: impl std::error::Error + Send + Sync + 'static,
) -> HandlerFailure<WorthQueryOperationBodyDenial> {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

impl OperationHandler<BodySchema, EditBinding> for BodyEditor {
    fn decide(
        &self,
        input: &Edit,
        reader: &mut DecisionReader<'_, '_, '_, BodySchema, EditBinding>,
    ) -> Result<EditTargets, HandlerFailure<WorthQueryOperationBodyDenial>> {
        let body = reader
            .resolve_entity(BodyRow::COL.id, input.body)
            .map_err(execution)?;
        reader.field(&body, BodyRow::COL.size).map_err(execution)?;
        if let Verb::StopTouching(_) = input.verb {
            reader
                .relations_from(Touches::reference(), &body)
                .map_err(execution)?;
        }
        let other = match input.verb {
            Verb::Touch(other)
            | Verb::StopTouching(other)
            | Verb::SplitOrbit(other)
            | Verb::RetireTouch(other) => {
                let other = reader
                    .resolve_entity(BodyRow::COL.id, other)
                    .map_err(execution)?;
                if matches!(input.verb, Verb::SplitOrbit(_)) {
                    reader
                        .relations_from(NextBody::reference(), &body)
                        .map_err(execution)?;
                    reader
                        .relations_from(NextBody::reference(), &other)
                        .map_err(execution)?;
                }
                Some(reader.mutation_target(&other).map_err(execution)?)
            }
            Verb::Resize(_) | Verb::AddFace { .. } => None,
        };
        Ok(EditTargets {
            body: reader.mutation_target(&body).map_err(execution)?,
            other,
        })
    }

    fn build_candidate(
        &self,
        input: &Edit,
        targets: EditTargets,
        writer: &mut CandidateWriter<'_, BodySchema, EditBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let body = writer.projected_entity(&targets.body).map_err(execution)?;
        match input.verb {
            Verb::Resize(size) => writer
                .write_field(&body, BodyRow::COL.size, size)
                .map_err(execution),
            Verb::AddFace { code, area } => {
                let key = WorthQueryApplicationEntityKey::new(format!("face-{code}"))
                    .map_err(execution)?;
                let face = writer
                    .create_entity_in_context(&body, Face::reference(), key)
                    .map_err(execution)?;
                writer
                    .initialize_field(&face, FaceRow::COL.code, code)
                    .map_err(execution)?;
                writer
                    .initialize_field(&face, FaceRow::COL.area, area)
                    .map_err(execution)?;
                let link = format!("body-face-{code}");
                writer
                    .link(BodyFace::reference(), link, &body, &face)
                    .map_err(execution)
            }
            Verb::Touch(id) => {
                let other = targets.other.expect("the decision resolved the other body");
                let other = writer.projected_entity(&other).map_err(execution)?;
                let link = format!("touches-{}-{id}", input.body);
                writer
                    .link(Touches::reference(), link, &body, &other)
                    .map_err(execution)
            }
            Verb::StopTouching(_) => {
                let other = targets.other.expect("the decision resolved the other body");
                let other = writer.projected_entity(&other).map_err(execution)?;
                writer
                    .unlink(Touches::reference(), &body, &other)
                    .map_err(execution)
            }
            Verb::SplitOrbit(id) => {
                let other = writer
                    .projected_entity(&targets.other.expect("resolved orbit partner"))
                    .map_err(execution)?;
                let next = NextBody::reference();
                writer.unlink(next, &body, &other).map_err(execution)?;
                writer.unlink(next, &other, &body).map_err(execution)?;
                writer
                    .link(next, format!("orbit-{}-self", input.body), &body, &body)
                    .map_err(execution)?;
                writer
                    .link(next, format!("orbit-{id}-self"), &other, &other)
                    .map_err(execution)
            }
            Verb::RetireTouch(id) => {
                let other = writer
                    .projected_entity(&targets.other.expect("resolved retired target"))
                    .map_err(execution)?;
                writer
                    .link(
                        RetiresTouch::reference(),
                        format!("retire-touch-{}-{id}", input.body),
                        &body,
                        &other,
                    )
                    .map_err(execution)
            }
        }
    }
}
