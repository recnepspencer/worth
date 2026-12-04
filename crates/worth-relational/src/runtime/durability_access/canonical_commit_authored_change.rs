//! The records one transported commit authored, as ordinary values.
//!
//! The change is data. It names records by the identities their authoring
//! runtime issued, so a receiver maps them to its own before it stages them.

use std::collections::{BTreeMap, BTreeSet};

mod backing;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{AspectKey, AspectValue, FieldKey};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyFieldsPort as _;
use worth_relational_contracts::internal_port::publication::patch::data::published_authoritative_patch::{
    PublishedAuthoritativePatchOperation as Operation, PublishedAuthoritativePatchOwnerPort as _,
    PublishedAuthoritativePatchValue as Value,
};

use worth_relational_contracts::internal_port::schema::data::current_publication_storage::{
    CurrentPublicationStorage, CurrentPublicationStorageOwnerPort as _,
};
use worth_relational_contracts::internal_port::schema::data::RelationalSchemaRegistryFieldsPort as _;

use crate::capabilities::SchemaSource as _;
use crate::execution::denial_cause::RelationalExecutionDenialCause;
use crate::facade::durability::ReadmittedCanonicalCommit;
use crate::facade::history::RelationalDescriptiveTouch as Touch;
use crate::facade::identity::{EntityId, KindId};
use crate::facade::publication::RecordStructuralChange as Structural;
use crate::facade::transactions::RecordRef;
use crate::history::data::{CanonicalCommitAuthorityKind, CanonicalCommitEnvelope};
use crate::runtime::RelationalRuntime;

/// What a commit made of one aspect of one record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RelationalAuthoredAspect {
    /// Exactly these fields.
    Whole(Vec<(FieldKey, AspectValue)>),
    Cleared,
    Edited {
        sets: Vec<(FieldKey, AspectValue)>,
        clears: Vec<FieldKey>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalAuthoredFate {
    Created,
    Updated,
    Removed,
}

/// What a commit made of one record.
#[derive(Clone, Debug)]
pub struct RelationalAuthoredRecord {
    pub record: RecordRef,
    pub kind: KindId,
    pub fate: RelationalAuthoredFate,
    pub aspects: Vec<(AspectKey, RelationalAuthoredAspect)>,
    /// Endpoints the commit named of a relation: those it was created with, or
    /// every pair a retarget touched.
    pub endpoints: Vec<(EntityId, EntityId)>,
}

/// Why a commit's change is not expressible as ordinary authored records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalAuthoredChangeRefusal {
    Request(RelationalExecutionDenialCause),
    /// A schema transition, a selection of retained records, or a movement that
    /// authors no version.
    NotAuthored,
    /// The record's aspects, kind or materialization cannot be carried as values.
    RecordOpaque(RelationalAuthoredOpacity),
    /// A text value names a symbol the commit's dictionary does not carry.
    SymbolMissing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelationalAuthoredOpacity {
    Aspect,
    Kind,
    Materialization,
    Scalar,
}

/// Detached authored records. Their residency follows the original execution
/// reservation until the projection is consumed.
pub struct RelationalAuthoredChange {
    records: Vec<RelationalAuthoredRecord>,
    _memory: Option<worth_execution::ExecutionMemoryReservation>,
}

impl RelationalAuthoredChange {
    pub fn records(&self) -> &[RelationalAuthoredRecord] {
        &self.records
    }
}

/// Read what `commit` authored of the kinds `carries` names, each text value
/// resolved through the dictionary the commit itself carries. Records of other
/// kinds are not read.
///
/// Complexity: O(touches + patch operations) of the one commit.
pub fn canonical_commit_authored_change(
    runtime: &RelationalRuntime,
    execution: &ExecutionRequest<'_, '_>,
    commit: &ReadmittedCanonicalCommit,
    mut carries: impl FnMut(&RecordRef, KindId) -> bool,
) -> Result<RelationalAuthoredChange, RelationalAuthoredChangeRefusal> {
    use RelationalAuthoredChangeRefusal as Refusal;
    let envelope = commit.envelope();
    if !matches!(
        envelope.authority_kind(),
        CanonicalCommitAuthorityKind::VersionedTransaction
    ) || envelope.schema_transition.is_some()
    {
        return Err(Refusal::NotAuthored);
    }
    let _lookups = backing::lookup_backing(execution, envelope)?;
    let touched = Touched::of(envelope).ok_or(Refusal::NotAuthored)?;
    let texts = Texts::of(envelope);
    let memory = backing::projection_backing(execution, envelope, &texts)?;
    let derived = derived_records(envelope);
    let ownership = runtime
        .schema_registry()
        .owner_current_publication_storage();
    let mut records = Vec::new();
    for patch in &envelope.patch.authoritative_record_patches {
        crate::execution::request_custody::check_request(execution).map_err(Refusal::Request)?;
        if derived.contains(&patch.target) {
            continue;
        }
        let opaque = |cause| Err(Refusal::RecordOpaque(cause));
        let birth = patch.relation_birth.as_ref();
        let kind = birth
            .map(|birth| birth.kind)
            .or_else(|| touched.kinds.get(&patch.target).copied());
        let operations = patch.authoritative_patch.full_grammar_operations();
        if ownership
            .as_ref()
            .is_some_and(|storage| ownership_metadata(storage, kind, operations))
            || kind.is_some_and(|kind| !carries(&patch.target, kind))
        {
            continue;
        }
        let fate = match patch.structural_change {
            Structural::Created => RelationalAuthoredFate::Created,
            Structural::Updated => RelationalAuthoredFate::Updated,
            Structural::Deleted | Structural::RetainedForAudit => RelationalAuthoredFate::Removed,
            _ => return opaque(RelationalAuthoredOpacity::Materialization),
        };
        if patch.contains_opaque_aspect {
            return opaque(RelationalAuthoredOpacity::Aspect);
        }
        let aspects = match fate {
            RelationalAuthoredFate::Removed => Vec::new(),
            _ => authored_aspects(&texts, operations)?,
        };
        let endpoints = match birth {
            Some(birth) => vec![(birth.source, birth.target)],
            None => touched.memberships(&patch.target, fate),
        };
        // A record whose payload and place both stand was touched by its
        // neighbours alone.
        if fate == RelationalAuthoredFate::Updated && aspects.is_empty() && endpoints.is_empty() {
            continue;
        }
        let Some(kind) = kind else {
            return opaque(RelationalAuthoredOpacity::Kind);
        };
        records.push(RelationalAuthoredRecord {
            record: patch.target.clone(),
            kind,
            fate,
            aspects,
            endpoints,
        });
    }
    Ok(RelationalAuthoredChange {
        records,
        _memory: memory,
    })
}

/// Late native ownership writes do not enter the authored touch graph.
/// The installed storage owns their kinds and exact aspect identities.
fn ownership_metadata(
    storage: &CurrentPublicationStorage,
    kind: Option<KindId>,
    operations: &[Operation],
) -> bool {
    if let Some(kind) = kind {
        return storage.metadata_kinds().contains(&kind);
    }
    let aspects = [
        storage.catalog_aspect,
        storage.publication_aspect,
        storage.edge_aspect,
        storage.position_aspect,
        storage.link_aspect,
    ];
    !operations.is_empty()
        && operations.iter().all(|operation| {
            let identity = match operation {
                Operation::WholeAspectSet {
                    aspect_identity, ..
                }
                | Operation::WholeAspectClear {
                    aspect_identity, ..
                }
                | Operation::FieldLevelPatch {
                    aspect_identity, ..
                } => aspect_identity,
            };
            aspects.contains(identity)
        })
}

fn derived_records(envelope: &CanonicalCommitEnvelope) -> BTreeSet<RecordRef> {
    envelope
        .output_origins()
        .flat_map(|origin| {
            origin
                .members
                .iter()
                .map(|member| RecordRef::Entity(member.id))
                .chain(
                    origin
                        .relations
                        .iter()
                        .map(|relation| RecordRef::Relation(relation.id)),
                )
        })
        .collect()
}

fn authored_aspects(
    texts: &Texts<'_>,
    operations: &[Operation],
) -> Result<Vec<(AspectKey, RelationalAuthoredAspect)>, RelationalAuthoredChangeRefusal> {
    use RelationalAuthoredChangeRefusal as Refusal;
    operations
        .iter()
        .map(|operation| {
            let authored = match operation {
                Operation::WholeAspectSet {
                    value: Value::Struct(value),
                    ..
                } => RelationalAuthoredAspect::Whole(
                    value
                        .fields()
                        .map(|(field, value)| Ok((field.clone(), texts.resolve(value)?)))
                        .collect::<Result<_, Refusal>>()?,
                ),
                // A platform record holds scalars; no authored column is one.
                Operation::WholeAspectSet {
                    value: Value::Scalar(_),
                    ..
                } => return Err(Refusal::RecordOpaque(RelationalAuthoredOpacity::Scalar)),
                Operation::WholeAspectClear { .. } => RelationalAuthoredAspect::Cleared,
                Operation::FieldLevelPatch {
                    field_sets,
                    field_clears,
                    ..
                } => RelationalAuthoredAspect::Edited {
                    sets: field_sets
                        .iter()
                        .map(|set| Ok((set.field.clone(), texts.resolve(&set.value)?)))
                        .collect::<Result<_, Refusal>>()?,
                    clears: field_clears.clone(),
                },
            };
            Ok((operation.aspect_key().clone(), authored))
        })
        .collect()
}

/// The kind and place each touched record has, from the commit's exact touches.
struct Touched {
    kinds: BTreeMap<RecordRef, KindId>,
    endpoints: BTreeMap<RecordRef, Vec<(EntityId, EntityId)>>,
}

impl Touched {
    fn of(envelope: &CanonicalCommitEnvelope) -> Option<Self> {
        let mut touched = Self {
            kinds: BTreeMap::new(),
            endpoints: BTreeMap::new(),
        };
        for touch in envelope.descriptive_touches().exact_touches()? {
            let (record, kind) = match touch {
                Touch::EntityLifecycle { entity, kind } => (RecordRef::Entity(*entity), *kind),
                Touch::RelationLifecycle { relation, kind } => {
                    (RecordRef::Relation(*relation), *kind)
                }
                Touch::FieldRevision { record, kind, .. } => (record.clone(), *kind),
                Touch::RelationMembership {
                    relation,
                    kind,
                    source,
                    target,
                } => {
                    let record = RecordRef::Relation(*relation);
                    let held = touched.endpoints.entry(record.clone()).or_default();
                    if !held.contains(&(*source, *target)) {
                        held.push((*source, *target));
                    }
                    (record, *kind)
                }
                Touch::AspectRevision { .. }
                | Touch::AdjacencyRevision { .. }
                | Touch::IndexMembership { .. }
                | Touch::IndexDefinition { .. }
                | Touch::AggregateTarget { .. }
                | Touch::ReachabilityRow { .. } => continue,
            };
            touched.kinds.insert(record, kind);
        }
        Some(touched)
    }

    fn memberships(
        &self,
        record: &RecordRef,
        fate: RelationalAuthoredFate,
    ) -> Vec<(EntityId, EntityId)> {
        match fate {
            RelationalAuthoredFate::Removed => Vec::new(),
            _ => self.endpoints.get(record).cloned().unwrap_or_default(),
        }
    }
}

/// The dictionary a commit carries with it.
struct Texts<'commit>(BTreeMap<u32, &'commit str>);

impl<'commit> Texts<'commit> {
    fn of(envelope: &'commit CanonicalCommitEnvelope) -> Self {
        let entries = &envelope.owner_symbol_texts().entries;
        Self(
            entries
                .iter()
                .map(|(symbol, text)| (symbol.0, text.as_str()))
                .collect(),
        )
    }

    fn resolve(&self, value: &AspectValue) -> Result<AspectValue, RelationalAuthoredChangeRefusal> {
        use worth_foundational::facade::InternedString;
        let AspectValue::String(InternedString::Symbol(symbol)) = value else {
            return Ok(value.clone());
        };
        self.0
            .get(&symbol.0)
            .map(|text| AspectValue::String(InternedString::Raw((*text).to_owned())))
            .ok_or(RelationalAuthoredChangeRefusal::SymbolMissing)
    }
}
