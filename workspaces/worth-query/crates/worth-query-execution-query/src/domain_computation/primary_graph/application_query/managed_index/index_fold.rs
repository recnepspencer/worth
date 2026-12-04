//! One index type names its Source root and everything its folds return.
use super::{
    source::service::ManagedSourceRoot, WorthQueryManagedIndexControl as Control,
    WorthQueryManagedIndexProviderStop as ProviderStop, WorthQueryManagedIndexSourceRow as Row,
    WorthQueryManagedIndexStop as Stop, WorthQueryManagedIndexWorkDenial as Denial,
};
use std::{
    any::Any,
    cmp::Ordering,
    convert::Infallible,
    ops::{Bound, RangeBounds},
};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::{
    application_query::ApplicationManagedIndexBinding, application_schema::ApplicationSchema,
};
use worth_relational::facade::runtime::CustomInvariantReadBudget;

/// The summary an installed index folds its Source into.
///
/// Declare it with `summary = Type` on `#[derive(WorthManagedIndex)]`. Invariant,
/// Session and decision folds then return that type from the index alone, and
/// `with_fold()` refuses a provider that folds anything else.
pub trait WorthQueryManagedIndexFold<S: ApplicationSchema>:
    ApplicationManagedIndexBinding<S>
{
    type Summary: Copy + Eq + Send + Sync + 'static;
}

/// The key an index's order starts with, so a fold can stop at a key.
pub trait WorthQueryManagedIndexRangeFold<S: ApplicationSchema>:
    WorthQueryManagedIndexFold<S>
{
    type Key: 'static;

    /// The row's key against `key`. It must never decrease along the order the
    /// index's provider gives its rows; a range fold descends by it.
    fn compare_key(
        row: Row<'_, S, Self>,
        key: &Self::Key,
        control: &Control<'_>,
    ) -> Result<Ordering, ProviderStop<Infallible>>;
}

/// Independently admitted summary of the actual committed or proposed Source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdmittedOrderedIndexFold<Summary> {
    summary: Summary,
}

impl<Summary> AdmittedOrderedIndexFold<Summary> {
    pub const fn summary(&self) -> &Summary {
        &self.summary
    }

    pub fn into_summary(self) -> Summary {
        self.summary
    }
}

type RowOrder<'key, S, I> =
    dyn Fn(Row<'_, S, I>, &Control<'_>) -> Result<Ordering, ProviderStop<Infallible>> + 'key;

/// Which rows of the Source a fold takes, in index order.
pub struct IndexRows<'key, S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>> {
    pub(super) lower: Bound<Box<RowOrder<'key, S, I>>>,
    pub(super) upper: Bound<Box<RowOrder<'key, S, I>>>,
}

impl<'key, S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>> IndexRows<'key, S, I> {
    /// Every row: the fold the tree's root already caches.
    pub fn all() -> Self {
        Self {
            lower: Bound::Unbounded,
            upper: Bound::Unbounded,
        }
    }

    pub fn between(keys: &'key impl RangeBounds<I::Key>) -> Self
    where
        I: WorthQueryManagedIndexRangeFold<S>,
    {
        Self {
            lower: Self::order(keys.start_bound()),
            upper: Self::order(keys.end_bound()),
        }
    }

    fn order(bound: Bound<&'key I::Key>) -> Bound<Box<RowOrder<'key, S, I>>>
    where
        I: WorthQueryManagedIndexRangeFold<S>,
    {
        bound.map(|key| {
            Box::new(move |row: Row<'_, S, I>, control: &Control<'_>| {
                I::compare_key(row, key, control)
            }) as Box<RowOrder<'key, S, I>>
        })
    }
}

/// `I`'s genuine maintained root. Native holds every Source root erased, so
/// this admission is the one place folds and probes recover the type.
pub struct IndexRootWitness<'root, S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>> {
    root: &'root ManagedSourceRoot<S, I>,
}

impl<'root, S, I> IndexRootWitness<'root, S, I>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
{
    pub fn admit(payload: &'root (dyn Any + Send + Sync)) -> Option<Self> {
        ManagedSourceRoot::from_payload(payload).map(|root| Self { root })
    }

    pub fn root(&self) -> &'root ManagedSourceRoot<S, I> {
        self.root
    }

    /// O(1) for the complete Source, O(log N) expected between two keys.
    pub fn fold(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        budget: Option<&CustomInvariantReadBudget<'_>>,
        rows: &IndexRows<'_, S, I>,
    ) -> Result<AdmittedOrderedIndexFold<I::Summary>, Denial>
    where
        I: WorthQueryManagedIndexFold<S>,
    {
        let mut summary = None::<I::Summary>;
        self.root.adapter.fold(
            execution,
            self.root.rows.view(&self.root.bindings, budget),
            self.root.nodes.as_ref(),
            rows,
            &mut summary,
        )?;
        summary
            .map(|summary| AdmittedOrderedIndexFold { summary })
            .ok_or(Denial::Controlled(Stop::SummaryUnavailable))
    }
}
