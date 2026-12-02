//! Which policy each column and relation merges by.
use std::collections::BTreeMap;
use std::marker::PhantomData;

use worth_foundational::facade::{AspectKey, AspectValue, FieldKey, ScalarAspectType};
use worth_merge_algebra::reconciler::{
    ComparatorVerdict, ConcurrentRule, CustomPolicyLaws, MergePolicy,
};
use worth_query_declaration::facade::application_schema::{
    fragment::{ColumnIdentity, RecordSelection},
    ApplicationFieldBindingOwnerKind, ApplicationRelationRef,
};
use worth_relational::facade::identity::KindId;

use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;

pub(super) mod description;

/// How a set of relations merges.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQuerySetDiscipline {
    /// Members are only added. A merge that would remove one is refused.
    UnionOnly,
    /// A remove consumes the adds it saw. An add that did not see it, and that
    /// it did not see, resolves by this rule.
    TombstonedDelta(ConcurrentRule),
}

impl WorthQuerySetDiscipline {
    pub(super) const fn policy(self) -> MergePolicy {
        match self {
            Self::UnionOnly => MergePolicy::UnionOnlySet,
            Self::TombstonedDelta(rule) => MergePolicy::TombstonedSet(rule),
        }
    }
}

/// The name and version of an installed comparator.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorthQueryCustomPolicyIdentity {
    pub name: &'static str,
    pub version: u32,
}

/// What a comparator decides between. An absent field is `None`.
#[derive(Clone, Copy, Debug)]
pub struct WorthQueryComparedValues<'a> {
    pub base: Option<&'a AspectValue>,
    pub target: Option<&'a AspectValue>,
    pub source: Option<&'a AspectValue>,
}

/// Must answer the same for the same values.
pub type WorthQueryMergeComparator = fn(WorthQueryComparedValues<'_>) -> ComparatorVerdict;

type InstalledComparator = (WorthQueryCustomPolicyIdentity, WorthQueryMergeComparator);

#[derive(Clone, Copy)]
pub(super) struct DeclaredColumn {
    pub(super) column: ColumnIdentity,
    pub(super) family: ScalarAspectType,
    pub(super) policy: MergePolicy,
    comparator: Option<InstalledComparator>,
}

/// The policies a program declares. A column it does not name fails on
/// conflict, and so does a relation.
pub struct WorthQueryMergePolicies<Schema> {
    pub(super) columns: Vec<DeclaredColumn>,
    pub(super) sets: Vec<(&'static str, WorthQuerySetDiscipline)>,
    schema: PhantomData<fn() -> Schema>,
}

impl<Schema> Default for WorthQueryMergePolicies<Schema> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Schema> WorthQueryMergePolicies<Schema> {
    pub const fn new() -> Self {
        Self {
            columns: Vec::new(),
            sets: Vec::new(),
            schema: PhantomData,
        }
    }

    /// Both sides' changes to this integer column add up.
    pub fn monotonic_counter<Field: RecordSelection>(self, field: Field) -> Self {
        self.column(field, MergePolicy::MonotonicCounter, None)
    }

    /// An installed comparator decides where both sides changed this column.
    pub fn custom<Field: RecordSelection>(
        self,
        field: Field,
        identity: WorthQueryCustomPolicyIdentity,
        laws: CustomPolicyLaws,
        comparator: WorthQueryMergeComparator,
    ) -> Self {
        self.column(
            field,
            MergePolicy::Custom(laws),
            Some((identity, comparator)),
        )
    }

    /// The targets of this relation are a set under each source.
    pub fn additive_set<Relation, From, To>(
        mut self,
        relation: ApplicationRelationRef<Schema, Relation, From, To>,
        discipline: WorthQuerySetDiscipline,
    ) -> Self {
        self.sets.push((relation.name(), discipline));
        self
    }

    fn column<Field: RecordSelection>(
        mut self,
        field: Field,
        policy: MergePolicy,
        comparator: Option<InstalledComparator>,
    ) -> Self {
        self.columns.push(DeclaredColumn {
            column: field.identity(),
            family: field.scalar_family(),
            policy,
            comparator,
        });
        self
    }

    /// Resolve every declaration against the installed layout, once.
    pub(super) fn install(
        &self,
        layout: &WorthQueryPrimaryGraphLayout,
    ) -> Result<InstalledMergePolicies, Denial> {
        let mut installed = InstalledMergePolicies::default();
        for declared in &self.columns {
            let column = declared.column;
            let (entity, aspect, field) = (column.entity(), column.aspect(), column.field());
            let undeclared = || Denial::PolicyColumnNotInstalled {
                entity: entity.to_owned(),
                field: field.to_owned(),
            };
            let (kind, locator) = match column.owner() {
                ApplicationFieldBindingOwnerKind::Entity => {
                    let installed = layout.field(entity, aspect, field).ok_or_else(undeclared)?;
                    (installed.entity_kind, &installed.locator)
                }
                ApplicationFieldBindingOwnerKind::Relation => (
                    layout.relation(entity).ok_or_else(undeclared)?.kind,
                    layout
                        .relation_field_locator(entity, aspect, field)
                        .ok_or_else(undeclared)?,
                ),
            };
            let key = FieldRef::of(locator).ok_or_else(undeclared)?;
            let counter = match declared.policy {
                MergePolicy::MonotonicCounter => {
                    Some(CounterType::of(declared.family).ok_or_else(|| {
                        Denial::CounterColumnNotInteger {
                            entity: entity.to_owned(),
                            field: field.to_owned(),
                        }
                    })?)
                }
                _ => None,
            };
            let policy = ColumnPolicy {
                policy: declared.policy,
                counter,
                comparator: declared.comparator,
            };
            let columns = match column.owner() {
                ApplicationFieldBindingOwnerKind::Entity => &mut installed.entity_columns,
                ApplicationFieldBindingOwnerKind::Relation => &mut installed.relation_columns,
            };
            if columns.insert((kind, key), policy).is_some() {
                return Err(Denial::PolicyDeclaredTwice {
                    entity: Some(entity.to_owned()),
                    name: field.to_owned(),
                });
            }
        }
        for (relation, discipline) in &self.sets {
            let kind = layout
                .relation(relation)
                .ok_or_else(|| Denial::PolicyRelationNotInstalled {
                    relation: (*relation).to_owned(),
                })?
                .kind;
            if installed.sets.insert(kind, *discipline).is_some() {
                return Err(Denial::PolicyDeclaredTwice {
                    entity: None,
                    name: (*relation).to_owned(),
                });
            }
        }
        Ok(installed)
    }
}

/// One field of one record kind's aspect.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct FieldRef {
    pub(super) aspect: AspectKey,
    pub(super) field: FieldKey,
}

impl FieldRef {
    pub(super) fn of(locator: &worth_foundational::facade::AspectFieldLocator) -> Option<Self> {
        let [field] = locator.field_path().fields() else {
            return None;
        };
        Some(Self {
            aspect: locator.aspect().aspect_key().clone(),
            field: field.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CounterType {
    Int8,
    Int16,
    Int32,
    Int64,
    UInt8,
    UInt16,
    UInt32,
    UInt64,
}

impl CounterType {
    pub(super) fn of(family: ScalarAspectType) -> Option<Self> {
        Some(match family {
            ScalarAspectType::Int8 => Self::Int8,
            ScalarAspectType::Int16 => Self::Int16,
            ScalarAspectType::Int32 => Self::Int32,
            ScalarAspectType::Int64 => Self::Int64,
            ScalarAspectType::UInt8 => Self::UInt8,
            ScalarAspectType::UInt16 => Self::UInt16,
            ScalarAspectType::UInt32 => Self::UInt32,
            ScalarAspectType::UInt64 => Self::UInt64,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct ColumnPolicy {
    pub(super) policy: MergePolicy,
    pub(super) counter: Option<CounterType>,
    pub(super) comparator: Option<InstalledComparator>,
}

impl ColumnPolicy {
    const FAIL_ON_CONFLICT: Self = Self {
        policy: MergePolicy::FailOnConflict,
        counter: None,
        comparator: None,
    };
}

#[derive(Default)]
pub(super) struct InstalledMergePolicies {
    entity_columns: BTreeMap<(KindId, FieldRef), ColumnPolicy>,
    relation_columns: BTreeMap<(KindId, FieldRef), ColumnPolicy>,
    sets: BTreeMap<KindId, WorthQuerySetDiscipline>,
}

impl InstalledMergePolicies {
    pub(super) fn column(&self, kind: KindId, field: &FieldRef) -> ColumnPolicy {
        self.entity_columns
            .get(&(kind, field.clone()))
            .copied()
            .unwrap_or(ColumnPolicy::FAIL_ON_CONFLICT)
    }

    pub(super) fn relation_column(&self, kind: KindId, field: &FieldRef) -> ColumnPolicy {
        self.relation_columns
            .get(&(kind, field.clone()))
            .copied()
            .unwrap_or(ColumnPolicy::FAIL_ON_CONFLICT)
    }

    pub(super) fn set(&self, kind: KindId) -> Option<WorthQuerySetDiscipline> {
        self.sets.get(&kind).copied()
    }
}
