//! Read-back of what a program declared about merging, by schema names.
use worth_merge_algebra::reconciler::{CustomPolicyLaws, MergePolicy};
use worth_query_declaration::facade::application_schema::ApplicationFieldBindingOwnerKind;

use super::{DeclaredColumn, WorthQueryMergePolicies, WorthQuerySetDiscipline};

/// Every column and relation set a program names, in canonical order.
///
/// Columns and relations the program does not name fail on conflict and are
/// not listed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MergePoliciesDescription {
    pub columns: Vec<DeclaredColumnPolicySummary>,
    pub sets: Vec<DeclaredSetPolicySummary>,
}

/// Whether a declared column belongs to an entity aspect or a relation payload.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DeclaredColumnOwner {
    Entity,
    Relation,
}

/// The policy a program declared for one column.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclaredColumnPolicy {
    /// Both sides' changes to the integer column add up.
    MonotonicCounter,
    /// An installed comparator decides where both sides changed the column.
    Custom {
        name: &'static str,
        version: u32,
        laws: CustomPolicyLaws,
    },
}

/// One declared column: `owner_name` is the entity, or the relation for a
/// relation payload field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeclaredColumnPolicySummary {
    pub owner: DeclaredColumnOwner,
    pub owner_name: String,
    pub aspect: String,
    pub field: String,
    pub policy: DeclaredColumnPolicy,
}

/// One relation whose targets merge as a set under each source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeclaredSetPolicySummary {
    pub relation: String,
    pub discipline: WorthQuerySetDiscipline,
}

impl<Schema> WorthQueryMergePolicies<Schema> {
    /// The declared policies, sorted by owner and name. Pure and infallible:
    /// it reads the declaration and does not resolve it against a layout.
    pub fn describe(&self) -> MergePoliciesDescription {
        let mut columns: Vec<_> = self.columns.iter().filter_map(column_summary).collect();
        columns.sort_by(|left, right| column_order(left).cmp(&column_order(right)));
        let mut sets: Vec<_> = self
            .sets
            .iter()
            .map(|(relation, discipline)| DeclaredSetPolicySummary {
                relation: (*relation).to_owned(),
                discipline: *discipline,
            })
            .collect();
        sets.sort_by(|left, right| left.relation.cmp(&right.relation));
        MergePoliciesDescription { columns, sets }
    }
}

fn column_order(summary: &DeclaredColumnPolicySummary) -> (DeclaredColumnOwner, &str, &str, &str) {
    (
        summary.owner,
        &summary.owner_name,
        &summary.aspect,
        &summary.field,
    )
}

/// Columns are only ever declared counter or custom; nothing else is listed.
fn column_summary(declared: &DeclaredColumn) -> Option<DeclaredColumnPolicySummary> {
    let policy = match (declared.policy, declared.comparator) {
        (MergePolicy::MonotonicCounter, _) => DeclaredColumnPolicy::MonotonicCounter,
        (MergePolicy::Custom(laws), Some((identity, _))) => DeclaredColumnPolicy::Custom {
            name: identity.name,
            version: identity.version,
            laws,
        },
        _ => return None,
    };
    let column = declared.column;
    Some(DeclaredColumnPolicySummary {
        owner: match column.owner() {
            ApplicationFieldBindingOwnerKind::Entity => DeclaredColumnOwner::Entity,
            ApplicationFieldBindingOwnerKind::Relation => DeclaredColumnOwner::Relation,
        },
        owner_name: column.entity().to_owned(),
        aspect: column.aspect().to_owned(),
        field: column.field().to_owned(),
        policy,
    })
}
