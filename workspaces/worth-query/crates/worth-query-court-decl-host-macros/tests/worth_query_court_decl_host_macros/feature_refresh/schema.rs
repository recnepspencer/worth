//! Parts, the parts each one is built from, and one operation editing them.
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryAction,
    WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget as Target, WorthQueryOperationBodyDenial,
};

pub const PARTS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("feature-refresh.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.feature-refresh",
    name = "feature_refresh",
    members(super::program::PartContribution)
)]
pub struct PartSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "feature_refresh", bindings = Codecs, members(Owner, Mapping, Part)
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
    relations(Inspects),
    reference(PartSchema, Records)
)]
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
    relations(DependsOn),
    reference(PartSchema, Records)
)]
pub struct Part;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(PartSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(to = Part, from = Owner, reference(PartSchema, Records))]
pub struct Inspects;

/// From a part to one it is built from.
#[derive(WorthQueryRelation)]
#[worth_query(
    to = Part,
    from = Part,
    reference(PartSchema, Records),
    acyclic,
    self_edges = false,
    unique = ApplicationRelationUniquenessScope::DirectedSemanticEdge,
)]
pub struct DependsOn;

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

/// A part's shape is its base plus the shapes it is built from, up to its cap.
#[derive(WorthQueryRecord)]
#[worth_query(
    bindings = Codecs, aspect = PartFacts, fragment = Records, entity = Part
)]
pub struct PartRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
    pub base: u64,
    #[worth_query(read_only)]
    pub cap: u64,
    pub shape: u64,
}

worth_query_structured_value_binding!(pub PartDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(PARTS, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in PartSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desk {
        idempotency: u64 = worth_query_identity!(PARTS, idempotency),
        denial: PartDenial,
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Verb {
    SetBase(u64),
    /// Takes the shape the part's sources give it now.
    Rebuild,
    BuildFrom(u64),
    StopBuildingFrom(u64),
    ReplaceSource {
        previous: u64,
        next: u64,
    },
    Retire,
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desk, namespace = PARTS, member,
    input = EditInput, operation = EditOp, binding = EditBinding,
    delivery = PartEdited, result = UnitApplicationValueBinding,
    decision = Edited, program, principal_only,
    access(
        read_entities: [Part];
        read_fields: [
            PartRow::COL.id, PartRow::COL.base, PartRow::COL.cap, PartRow::COL.shape,
        ];
        read_relations: [DependsOn];
        writes: [PartRow::COL.base, PartRow::COL.shape];
        links: [DependsOn];
        unlinks: [DependsOn];
        deletes: [Part];
    )
)]
pub struct Edit {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub verb: Verb,
}
/// Both written fields are the same selection type.

/// Refreshing a part rebuilds it.
impl From<u64> for Edit {
    fn from(part: u64) -> Self {
        let verb = Verb::Rebuild;
        Self { part, verb }
    }
}

pub struct Edited {
    part: Target<PartSchema, Part>,
    /// The part this one is, or was, built from.
    other: Option<Target<PartSchema, Part>>,
    /// The parts built from this one.
    consumers: Vec<Target<PartSchema, Part>>,
    replaced_source: Option<Target<PartSchema, Part>>,
    shape: u64,
}

/// Edits parts, keeping which parts it rebuilt.
#[derive(Clone, Default)]
pub struct PartEditor {
    pub rebuilt: Arc<Mutex<Vec<u64>>>,
    observer: Arc<Mutex<Option<RebuildObserver>>>,
    rebuild_refusal: Arc<Mutex<Option<(u64, Failure)>>>,
}

struct RebuildObserver {
    part: u64,
    observe: Box<dyn FnOnce() + Send>,
}

impl PartEditor {
    pub(super) fn refuse_rebuild(&self, part: u64, failure: Failure) {
        assert!(self
            .rebuild_refusal
            .lock()
            .unwrap()
            .replace((part, failure))
            .is_none());
    }

    pub(super) fn during_rebuild(&self, part: u64, observe: impl FnOnce() + Send + 'static) {
        let mut observer = self.observer.lock().unwrap();
        assert!(observer.is_none());
        *observer = Some(RebuildObserver {
            part,
            observe: Box::new(observe),
        });
    }

    fn observe_rebuild(&self, part: u64) {
        let selected = {
            let mut observer = self.observer.lock().unwrap();
            observer
                .as_ref()
                .is_some_and(|observer| observer.part == part)
                .then(|| observer.take().unwrap())
        };
        if let Some(observer) = selected {
            (observer.observe)();
        }
    }
}

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

impl OperationHandler<PartSchema, EditBinding> for PartEditor {
    fn decide(
        &self,
        input: &Edit,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, EditBinding>,
    ) -> Result<Edited, Failure> {
        if matches!(input.verb, Verb::Rebuild) {
            self.observe_rebuild(input.part);
            let mut refusal = self.rebuild_refusal.lock().unwrap();
            if refusal
                .as_ref()
                .is_some_and(|(part, _)| *part == input.part)
            {
                return Err(refusal.take().unwrap().1);
            }
        }
        let number = |found: Option<u64>| found.expect("every part holds every field");
        let part = reader
            .resolve_entity(PartRow::COL.id, input.part)
            .map_err(execution)?;
        let cap = reader.field(&part, PartRow::COL.cap).map_err(execution)?;
        let base = reader.field(&part, PartRow::COL.base).map_err(execution)?;
        reader.field(&part, PartRow::COL.shape).map_err(execution)?;
        let mut shape = match input.verb {
            Verb::SetBase(base) => base,
            _ => number(base),
        };
        let sources = reader
            .relations_from(DependsOn::reference(), &part)
            .map_err(execution)?;
        for link in sources {
            let source = reader.field(link.to(), PartRow::COL.shape);
            shape += number(source.map_err(execution)?);
        }
        let mut consumers = Vec::new();
        if let Verb::Retire = input.verb {
            reader.entity(&part, Part::reference()).map_err(execution)?;
            let links = reader.relations_to(DependsOn::reference(), &part);
            for link in links.map_err(execution)? {
                consumers.push(reader.mutation_target(link.from()).map_err(execution)?);
            }
        }
        let other = match input.verb {
            Verb::BuildFrom(other)
            | Verb::StopBuildingFrom(other)
            | Verb::ReplaceSource { next: other, .. } => {
                let other = reader
                    .resolve_entity(PartRow::COL.id, other)
                    .map_err(execution)?;
                Some(reader.mutation_target(&other).map_err(execution)?)
            }
            Verb::SetBase(_) | Verb::Rebuild | Verb::Retire => None,
        };
        let replaced_source = if let Verb::ReplaceSource { previous, .. } = input.verb {
            let previous = reader
                .resolve_entity(PartRow::COL.id, previous)
                .map_err(execution)?;
            Some(reader.mutation_target(&previous).map_err(execution)?)
        } else {
            None
        };
        Ok(Edited {
            replaced_source,
            part: reader.mutation_target(&part).map_err(execution)?,
            other,
            consumers,
            shape: shape.min(number(cap)),
        })
    }

    fn build_candidate(
        &self,
        input: &Edit,
        edited: Edited,
        writer: &mut CandidateWriter<'_, PartSchema, EditBinding>,
    ) -> Result<(), Failure> {
        let part = writer.projected_entity(&edited.part).map_err(execution)?;
        let other = match &edited.other {
            Some(other) => Some(writer.projected_entity(other).map_err(execution)?),
            None => None,
        };
        match (input.verb, other) {
            (Verb::SetBase(base), _) => {
                writer
                    .write_field(&part, PartRow::COL.base, base)
                    .map_err(execution)?;
                writer.write_field(&part, PartRow::COL.shape, edited.shape)
            }
            (Verb::Rebuild, _) => {
                self.rebuilt.lock().unwrap().push(input.part);
                writer.write_field(&part, PartRow::COL.shape, edited.shape)
            }
            (Verb::BuildFrom(id), Some(source)) => {
                let link = format!("depends-{}-{id}", input.part);
                writer.link(DependsOn::reference(), link, &part, &source)
            }
            (Verb::StopBuildingFrom(_), Some(source)) => {
                writer.unlink(DependsOn::reference(), &part, &source)
            }
            (Verb::ReplaceSource { next, .. }, Some(source)) => {
                let previous = writer
                    .projected_entity(edited.replaced_source.as_ref().unwrap())
                    .map_err(execution)?;
                writer
                    .unlink(DependsOn::reference(), &part, &previous)
                    .map_err(execution)?;
                let link = format!("depends-{}-{next}", input.part);
                writer.link(DependsOn::reference(), link, &part, &source)
            }
            (Verb::Retire, _) => {
                for consumer in &edited.consumers {
                    let consumer = writer.projected_entity(consumer).map_err(execution)?;
                    writer
                        .unlink(DependsOn::reference(), &consumer, &part)
                        .map_err(execution)?;
                }
                writer.delete_entity(Part::reference(), &part)
            }
            (Verb::BuildFrom(_) | Verb::StopBuildingFrom(_) | Verb::ReplaceSource { .. }, None) => {
                unreachable!("the decision resolved the other part")
            }
        }
        .map_err(execution)
    }
}
