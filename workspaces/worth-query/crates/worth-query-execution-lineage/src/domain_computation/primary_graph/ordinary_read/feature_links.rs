//! The links downstream of one feature, observed as a reading.
use std::{
    collections::{BTreeMap, BTreeSet},
    marker::PhantomData,
};

use worth_relational::facade::identity::EntityId;

use super::projection::InspectProjectionReader;
use super::reading::{WorthQueryReading, WorthQueryReadingMeta, WorthQuerySessionReading};
use crate::domain_computation::primary_graph::{
    WorthQueryInvariantEntityIdentity, WorthQueryManagedComputationCheckpoint,
    WorthQueryManagedComputationDenial,
};
use worth_query_declaration::facade::{
    application_program::{FeatureDependsOn, FeatureKeyValue},
    application_schema::{fragment::Relation, ApplicationSchema},
};
use worth_query_execution_contracts::facade::WorthQueryInvariantProjectionTraversalDenial;

/// How a family of features is refreshed in a session.
///
/// `Output` answers what one feature produces, rooted at the feature itself.
/// A refresh that leaves it equal refreshes nothing further down.
pub trait WorthQueryFeatureRefresh<S: ApplicationSchema>: FeatureDependsOn<S> {
    type Output: WorthQuerySessionReading<
        S,
        Root = <Self as FeatureDependsOn<S>>::Key,
        Parameters = (),
    >;
}

/// Some features of one family, every feature reachable downstream of them,
/// and the links observed on the way.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryFeatureLinks<Key> {
    features: BTreeSet<Key>,
    identities: BTreeMap<EntityId, Key>,
    links: BTreeSet<(Key, Key)>,
}

impl<Key> Default for WorthQueryFeatureLinks<Key> {
    fn default() -> Self {
        Self {
            features: BTreeSet::new(),
            identities: BTreeMap::new(),
            links: BTreeSet::new(),
        }
    }
}

impl<Key: Ord> WorthQueryFeatureLinks<Key> {
    /// Adds a feature. Answers whether it was new.
    pub fn insert(&mut self, feature: Key) -> bool {
        self.features.insert(feature)
    }

    pub fn contains(&self, feature: &Key) -> bool {
        self.features.contains(feature)
    }

    /// Adds the link from `consumer` to its `source`.
    pub fn link(&mut self, consumer: Key, source: Key) {
        self.links.insert((consumer, source));
    }

    /// Joins the links downstream of other features.
    pub fn absorb(&mut self, other: &Self)
    where
        Key: Clone,
    {
        self.features.extend(other.features.iter().cloned());
        self.identities
            .extend(other.identities.iter().map(|(id, key)| (*id, key.clone())));
        self.links.extend(other.links.iter().cloned());
    }

    /// The installed feature key for a disclosed native identity in this cone.
    pub fn observed_key(&self, id: EntityId) -> Option<&Key> {
        self.identities.get(&id)
    }

    pub fn features(&self) -> impl Iterator<Item = &Key> {
        self.features.iter()
    }

    /// Each link as `(consumer, source)`.
    pub fn links(&self) -> impl Iterator<Item = (&Key, &Key)> {
        self.links
            .iter()
            .map(|(consumer, source)| (consumer, source))
    }
}

/// Why the links of a family could not be observed.
#[derive(Debug)]
pub enum WorthQueryFeatureLinksDenial {
    Traversal(WorthQueryInvariantProjectionTraversalDenial),
    /// A linked feature holds no key.
    Unnamed,
}

worth_query_admission::query_denial_report!(
    WorthQueryFeatureLinksDenial, "query.execution.feature_links",
    "The links between features could not be observed.",
    match {
        Self::Traversal(cause) => (from cause),
        Self::Unnamed => (Invariant),
    }
);

/// Walks one family's links downstream of the root, and observes the root's
/// own sources.
pub struct WorthQueryFeatureLinksReading<F>(PhantomData<fn() -> F>);

impl<F> Default for WorthQueryFeatureLinksReading<F> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<S, F> WorthQueryReadingMeta<S> for WorthQueryFeatureLinksReading<F>
where
    S: ApplicationSchema,
    F: WorthQueryFeatureRefresh<S>,
{
    const IDENTITY: &'static str = F::IDENTITY;
    const VERSION: u32 = 1;
    type Operation = F::LinksRead;
    type Scope = F::Feature;
    type Parameters = ();
    type Stopped = WorthQueryFeatureLinksDenial;
}

impl<S, F> WorthQueryReading<S> for WorthQueryFeatureLinksReading<F>
where
    S: ApplicationSchema,
    F: WorthQueryFeatureRefresh<S>,
    FeatureKeyValue<S, F>: Ord + Clone + Send,
{
    type Observation = WorthQueryFeatureLinks<FeatureKeyValue<S, F>>;
    type Value = WorthQueryFeatureLinks<FeatureKeyValue<S, F>>;

    /// Complexity: O(features + links) reached from the root, each read once.
    fn observe(
        &self,
        reader: &mut InspectProjectionReader<'_, '_, S, F::LinksRead>,
        root: &WorthQueryInvariantEntityIdentity<S, F::Feature>,
        (): &(),
    ) -> Result<Self::Observation, WorthQueryFeatureLinksDenial> {
        use WorthQueryFeatureLinksDenial as Denial;
        const {
            assert!(
                <F::DependsOn as Relation>::ACYCLIC,
                "features depend on one another through an `acyclic` relation"
            );
        }
        let mut found = WorthQueryFeatureLinks::default();
        let key = reader.field(root, F::key()).ok_or(Denial::Unnamed)?;
        found.identities.insert(root.entity_id, key.clone());
        found.insert(FeatureKeyValue::<S, F>::clone(&key));
        let sources = reader
            .relations_from(F::depends_on(), root)
            .map_err(Denial::Traversal)?;
        for link in sources {
            let source = reader.field(link.to(), F::key()).ok_or(Denial::Unnamed)?;
            found.identities.insert(link.to().entity_id, source.clone());
            found.link(FeatureKeyValue::<S, F>::clone(&key), source);
        }
        let mut frontier = vec![(root.clone(), key)];
        while let Some((source, source_key)) = frontier.pop() {
            let links = reader
                .relations_to(F::depends_on(), &source)
                .map_err(Denial::Traversal)?;
            for link in links {
                let key = reader.field(link.from(), F::key()).ok_or(Denial::Unnamed)?;
                found.identities.insert(link.from().entity_id, key.clone());
                found.link(FeatureKeyValue::<S, F>::clone(&key), source_key.clone());
                if found.insert(FeatureKeyValue::<S, F>::clone(&key)) {
                    frontier.push((link.into_from(), key));
                }
            }
        }
        Ok(found)
    }

    fn compute(
        &self,
        found: Self::Observation,
        _: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<Self::Value, WorthQueryManagedComputationDenial<WorthQueryFeatureLinksDenial>> {
        Ok(found)
    }
}

impl<S, F> WorthQuerySessionReading<S> for WorthQueryFeatureLinksReading<F>
where
    S: ApplicationSchema,
    F: WorthQueryFeatureRefresh<S>,
    FeatureKeyValue<S, F>: Ord + Clone + Send,
{
    type Context = <F::Output as WorthQuerySessionReading<S>>::Context;
    type Root = F::Key;

    fn root() -> F::Key {
        F::key()
    }
}
