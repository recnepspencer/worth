//! What a caller asks to be shown, admitted before anything is read.
//!
//! A scope is part of the program: it names columns, relations and kinds of
//! record, never records. Whether it is admitted depends on nothing else, and an
//! admitted scope is all the caller can be shown. Shared review records are
//! filtered by their installed emergency-elevation discriminator.
use std::collections::{BTreeMap, BTreeSet};
use std::marker::PhantomData;

use worth_merge_algebra::disclosure::{check_predeclared, Disclosure};
use worth_query_declaration::facade::application_schema::{
    fragment::{ColumnIdentity, RecordSelection},
    ApplicationEntityRef, ApplicationRelationRef,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::history::RelationalDescriptiveTouch as Touch;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::transactions::RecordRef;

use super::policies::FieldRef;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;

/// The columns, relations and kinds of record a caller may be shown.
pub struct WorthQueryDisclosureScope<Schema> {
    entities: Vec<&'static str>,
    columns: Vec<ColumnIdentity>,
    relations: Vec<&'static str>,
    schema: PhantomData<fn() -> Schema>,
}

impl<Schema> Default for WorthQueryDisclosureScope<Schema> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Schema> WorthQueryDisclosureScope<Schema> {
    pub const fn new() -> Self {
        Self {
            entities: Vec::new(),
            columns: Vec::new(),
            relations: Vec::new(),
            schema: PhantomData,
        }
    }

    /// Which records of this kind exist.
    pub fn entity<Entity>(mut self, entity: ApplicationEntityRef<Schema, Entity>) -> Self {
        self.entities.push(entity.name());
        self
    }

    /// The values of this column. A unique column names its record.
    pub fn column<Field: RecordSelection>(mut self, field: Field) -> Self {
        self.columns.push(field.identity());
        self
    }

    /// Which records this relation joins.
    pub fn relation<Relation, From, To>(
        mut self,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
    ) -> Self {
        self.relations.push(relation.name());
        self
    }

    /// Every subject the scope names. Reading one of them reads others: a column
    /// its record and the keys that record corresponds by, a relation the records
    /// it joins. `whole` adds them all.
    pub(super) fn subjects(
        &self,
        layout: &WorthQueryPrimaryGraphLayout,
        whole: bool,
    ) -> Result<BTreeSet<Subject>, Denial> {
        let missing = |name: &str| Denial::ScopeNotInstalled {
            name: name.to_owned(),
        };
        let mut subjects = BTreeSet::new();
        let mut entities = BTreeSet::new();
        for name in &self.entities {
            entities.insert(layout.entity_kind(name).ok_or_else(|| missing(name))?);
        }
        for column in &self.columns {
            let (entity, aspect, name) = (column.entity(), column.aspect(), column.field());
            let field = layout.field(entity, aspect, name);
            let field = field.ok_or_else(|| missing(name))?;
            let key = FieldRef::of(&field.locator).ok_or_else(|| missing(name))?;
            subjects.insert(Subject::Column(field.entity_kind, key));
            if whole {
                entities.insert(field.entity_kind);
            }
        }
        for name in &self.relations {
            let relation = layout.relation(name).ok_or_else(|| missing(name))?;
            subjects.insert(Subject::Relation(relation.kind));
            if whole {
                entities.extend([relation.from, relation.to]);
            }
        }
        for kind in entities {
            subjects.insert(Subject::Entity(kind));
            if whole {
                let keys = layout.unique_columns(kind);
                let keys = keys.filter_map(|(locator, _)| FieldRef::of(locator));
                subjects.extend(keys.map(|key| Subject::Column(kind, key)));
            }
        }
        Ok(subjects)
    }
}

/// One thing a caller can be shown or not.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Subject {
    Entity(KindId),
    Relation(KindId),
    Column(KindId, FieldRef),
}

/// What a caller holds: the whole product, or the scopes granted to it.
pub struct WorthQueryDisclosureGrant<'a, Schema> {
    pub whole: bool,
    pub scopes: Vec<&'a WorthQueryDisclosureScope<Schema>>,
}

/// A scope its caller may be shown. A diff or preview reads nothing outside it.
#[derive(Clone, Debug)]
pub struct WorthQueryAdmittedDisclosure(pub(super) Projection);

impl WorthQueryAdmittedDisclosure {
    /// Whether the whole product is shown. It depends on the grant alone.
    pub const fn is_whole(&self) -> bool {
        self.0.is_whole()
    }
}

/// Admit what a caller asks to be shown. `None` asks for the whole product.
pub fn admit_disclosure<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    declared: Option<&WorthQueryDisclosureScope<Schema>>,
    grant: &WorthQueryDisclosureGrant<'_, Schema>,
) -> Result<WorthQueryAdmittedDisclosure, Denial> {
    let Some(declared) = declared else {
        return match grant.whole {
            true => Ok(WorthQueryAdmittedDisclosure(Projection::Whole)),
            false => Err(Denial::DisclosureInsufficient),
        };
    };
    let provider = application.inner.runtime.primary_provider_ref();
    let layout = provider.graph_ref().layout_ref();
    let declared = declared.subjects(&layout, true)?;
    let mut granted = BTreeSet::new();
    for scope in &grant.scopes {
        granted.extend(scope.subjects(&layout, false)?);
    }
    let mut ranks = BTreeMap::new();
    for subject in declared.iter().chain(&granted) {
        let next = ranks.len() as u64;
        ranks.entry(subject).or_insert(next);
    }
    let ranked = |subjects: &BTreeSet<Subject>| subjects.iter().map(|one| ranks[one]).collect();
    let admitted = match grant.whole {
        true => Disclosure::Admitted,
        false => check_predeclared(&ranked(&declared), &ranked(&granted)),
    };
    match admitted {
        Disclosure::Admitted => Ok(WorthQueryAdmittedDisclosure(Projection::Within {
            declared,
            reach: None,
        })),
        Disclosure::Insufficient => Err(Denial::DisclosureInsufficient),
    }
}

/// The part of every record a diff or preview reads.
#[derive(Clone, Debug)]
pub(super) enum Projection {
    Whole,
    /// What the declared subjects name, of every record a principal's reach
    /// allows, where it has one.
    Within {
        declared: BTreeSet<Subject>,
        reach: Option<ReachAllowed>,
    },
}

/// The records of the kinds a reach covers that a principal is shown: those it
/// reaches, and no other record of those kinds, touched or not.
#[derive(Clone, Debug)]
pub(super) struct ReachAllowed {
    covered: BTreeSet<KindId>,
    allowed: BTreeSet<EntityId>,
}

impl Projection {
    pub(super) const fn is_whole(&self) -> bool {
        matches!(self, Self::Whole)
    }

    /// The same projection, showing of the `covered` kinds only `allowed` records.
    /// The whole product is shown whole.
    pub(super) fn within_reach(
        self,
        covered: BTreeSet<KindId>,
        allowed: BTreeSet<EntityId>,
    ) -> Self {
        match self {
            Self::Whole => Self::Whole,
            Self::Within { declared, .. } => Self::Within {
                declared,
                reach: Some(ReachAllowed { covered, allowed }),
            },
        }
    }

    /// Whether some records are shown only where a reach allows them.
    pub(super) const fn filters_records(&self) -> bool {
        matches!(self, Self::Within { reach: Some(_), .. })
    }

    /// Whether a record of `kind` is shown at all. One a reach does not allow is
    /// no record: nothing of it, nor any relation joining it, is read.
    pub(super) fn shows_record(&self, kind: KindId, record: EntityId) -> bool {
        match self {
            Self::Within {
                reach: Some(reach), ..
            } => !reach.covered.contains(&kind) || reach.allowed.contains(&record),
            _ => true,
        }
    }

    fn shows(&self, subject: impl FnOnce() -> Subject) -> bool {
        match self {
            Self::Whole => true,
            Self::Within { declared, .. } => declared.contains(&subject()),
        }
    }

    pub(super) fn shows_entity(&self, kind: KindId) -> bool {
        self.shows(|| Subject::Entity(kind))
    }

    /// Whether the relation membership is disclosed.
    pub(super) fn shows_relation(&self, kind: KindId) -> bool {
        self.shows(|| Subject::Relation(kind))
    }

    pub(super) fn shows_column(&self, kind: KindId, field: &FieldRef) -> bool {
        self.shows(|| Subject::Column(kind, field.clone()))
    }

    /// Whether a commit's touch is of something shown. A touch of anything else
    /// must not make its record one the commit touched.
    pub(super) fn shows_touch(&self, touch: &Touch) -> bool {
        match touch {
            Touch::EntityLifecycle { kind, .. } => self.shows_entity(*kind),
            Touch::RelationLifecycle { kind, .. } | Touch::RelationMembership { kind, .. } => {
                self.shows_relation(*kind)
            }
            Touch::FieldRevision {
                record,
                kind,
                aspect,
                path,
                ..
            } => match record {
                RecordRef::Relation(_) => self.is_whole(),
                RecordRef::Entity(_) => match path.fields() {
                    [field] => self.shows_column(
                        *kind,
                        &FieldRef {
                            aspect: aspect.clone(),
                            field: field.clone(),
                        },
                    ),
                    _ => self.is_whole(),
                },
            },
            _ => self.is_whole(),
        }
    }
}
