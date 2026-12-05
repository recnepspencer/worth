use crate::archive_decode_authority::ARCHIVE_DECODE;
use std::marker::PhantomData;
use std::num::NonZeroU64;

/// Provider identity for invariants installed on the primary relational graph.
pub const PRIMARY_RELATIONAL_PROVIDER: &str = "primary-relational-provider";

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApplicationInvariantExecutionPoint {
    CommitBoundary,
    MutationSensitive,
    SnapshotPublication,
}

impl ApplicationInvariantExecutionPoint {
    /// Names this execution point in the durable canonical manifest record that
    /// the application program revision digests.
    ///
    /// The token is decided here rather than derived from the Rust variant
    /// spelling, so renaming a variant is a compile-time-visible decision
    /// instead of a silent change of every program's content identity.
    pub const fn canonical_token(self) -> &'static str {
        match self {
            Self::CommitBoundary => "CommitBoundary",
            Self::MutationSensitive => "MutationSensitive",
            Self::SnapshotPublication => "SnapshotPublication",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApplicationInvariantEnforcement {
    BlockCommit,
    BlockPublication,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApplicationInvariantGroup {
    StorageCoherence,
    VersionVisibility,
    AdjacencyIntegrity,
    IdentityCoherence,
    SchemaCompliance,
    LineageIntegrity,
    PublicationCoherence,
    RelationIntegrity,
}

pub use worth_foundational::InvariantCostClass as ApplicationInvariantCostPosture;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApplicationInvariantScopeTarget {
    Entity(String),
    Relation(String),
}

impl ApplicationInvariantScopeTarget {
    pub fn entity<E: super::fragment::Entity>() -> Self {
        Self::Entity(E::NAME.to_owned())
    }

    pub fn relation<R: super::fragment::Relation>() -> Self {
        Self::Relation(R::NAME.to_owned())
    }

    pub fn column(selection: impl super::fragment::RecordSelection) -> Self {
        let column = selection.identity();
        match column.owner() {
            super::ApplicationFieldBindingOwnerKind::Entity => {
                Self::Entity(column.entity().to_owned())
            }
            super::ApplicationFieldBindingOwnerKind::Relation => {
                Self::Relation(column.entity().to_owned())
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationInvariantOperationalContract {
    enforcement: ApplicationInvariantEnforcement,
    required_groups: Vec<ApplicationInvariantGroup>,
    read_closure: Vec<ApplicationInvariantScopeTarget>,
    applicability: Vec<ApplicationInvariantScopeTarget>,
    provider: String,
    cost_posture: ApplicationInvariantCostPosture,
}

impl ApplicationInvariantOperationalContract {
    /// Whether this provider is supported on the primary relational graph.
    pub const fn is_primary_relational_provider(provider: &str) -> bool {
        const EXPECTED: &[u8] = PRIMARY_RELATIONAL_PROVIDER.as_bytes();
        matches!(provider.as_bytes(), EXPECTED)
    }

    pub fn new(
        enforcement: ApplicationInvariantEnforcement,
        required_groups: impl IntoIterator<Item = ApplicationInvariantGroup>,
        read_closure: impl IntoIterator<Item = ApplicationInvariantScopeTarget>,
        applicability: impl IntoIterator<Item = ApplicationInvariantScopeTarget>,
        provider: impl Into<String>,
        cost_posture: ApplicationInvariantCostPosture,
    ) -> Self {
        let mut required_groups = required_groups.into_iter().collect::<Vec<_>>();
        required_groups.sort();
        required_groups.dedup();
        let mut read_closure = read_closure.into_iter().collect::<Vec<_>>();
        read_closure.sort();
        read_closure.dedup();
        let mut applicability = applicability.into_iter().collect::<Vec<_>>();
        applicability.sort();
        applicability.dedup();
        Self {
            enforcement,
            required_groups,
            read_closure,
            applicability,
            provider: provider.into(),
            cost_posture,
        }
    }
    pub const fn enforcement(&self) -> ApplicationInvariantEnforcement {
        self.enforcement
    }
    pub fn required_groups(&self) -> &[ApplicationInvariantGroup] {
        &self.required_groups
    }
    pub fn read_closure(&self) -> &[ApplicationInvariantScopeTarget] {
        &self.read_closure
    }
    pub fn applicability(&self) -> &[ApplicationInvariantScopeTarget] {
        &self.applicability
    }
    pub fn provider(&self) -> &str {
        &self.provider
    }
    pub const fn cost_posture(&self) -> ApplicationInvariantCostPosture {
        self.cost_posture
    }
}

pub trait ApplicationInvariantMarkerIdentity<Schema>: Sized + 'static {
    const IDENTIFIER: &'static str;
    const MAJOR: u16;
    const MINOR: u16;

    fn reference() -> ApplicationInvariantRef<Schema, Self> {
        ApplicationInvariantRef(PhantomData)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct ApplicationInvariantRef<Schema, Invariant>(PhantomData<fn() -> (Schema, Invariant)>);

impl<Schema, Invariant> Copy for ApplicationInvariantRef<Schema, Invariant> {}
impl<Schema, Invariant> Clone for ApplicationInvariantRef<Schema, Invariant> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Schema, Invariant> ApplicationInvariantRef<Schema, Invariant>
where
    Invariant: ApplicationInvariantMarkerIdentity<Schema>,
{
    pub const fn identifier(self) -> &'static str {
        Invariant::IDENTIFIER
    }
    pub const fn major(self) -> u16 {
        Invariant::MAJOR
    }
    pub const fn minor(self) -> u16 {
        Invariant::MINOR
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RelationalInvariantWorkBudget(Option<NonZeroU64>);

impl RelationalInvariantWorkBudget {
    pub const fn new(maximum_work_units: Option<NonZeroU64>) -> Self {
        Self(maximum_work_units)
    }
    pub const fn maximum_work_units(self) -> Option<NonZeroU64> {
        self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationInvariantDefinition<Schema, Invariant> {
    reference: ApplicationInvariantRef<Schema, Invariant>,
    execution_point: ApplicationInvariantExecutionPoint,
    work_budget: RelationalInvariantWorkBudget,
    operational: ApplicationInvariantOperationalContract,
    managed_indexes: Vec<(
        crate::application_query::ErasedApplicationManagedIndexDefinition,
        bool,
    )>,
    managed_index_cold: worth_foundational::facade::ManagedIndexColdSourcePosture,
}

impl<Schema, Invariant> ApplicationInvariantDefinition<Schema, Invariant>
where
    Invariant: ApplicationInvariantMarkerIdentity<Schema>,
{
    pub const fn new(
        reference: ApplicationInvariantRef<Schema, Invariant>,
        execution_point: ApplicationInvariantExecutionPoint,
        work_budget: RelationalInvariantWorkBudget,
        operational: ApplicationInvariantOperationalContract,
    ) -> Self {
        Self {
            reference,
            execution_point,
            work_budget,
            operational,
            managed_indexes: Vec::new(),
            managed_index_cold: worth_foundational::facade::ManagedIndexColdSourcePosture::Refuse,
        }
    }

    pub const fn reference(&self) -> ApplicationInvariantRef<Schema, Invariant> {
        self.reference
    }
    pub const fn execution_point(&self) -> ApplicationInvariantExecutionPoint {
        self.execution_point
    }
    pub const fn work_budget(&self) -> RelationalInvariantWorkBudget {
        self.work_budget
    }
    pub fn operational(&self) -> &ApplicationInvariantOperationalContract {
        &self.operational
    }

    pub fn managed_index_cold_sources(
        mut self,
        posture: crate::application_query::ApplicationManagedIndexColdSource,
    ) -> Self {
        self.managed_index_cold = posture;
        self
    }

    pub fn managed_index_sources(
        &self,
    ) -> impl Iterator<Item = crate::application_query::ApplicationInvariantManagedIndexSource> + '_
    {
        self.managed_indexes.iter().map(|(index, dispatches)| {
            crate::application_query::ApplicationInvariantManagedIndexSource::from_untrusted_parts(
                ARCHIVE_DECODE,
                index.clone(),
                self.managed_index_cold,
                *dispatches,
            )
        })
    }
}

impl<Schema, Invariant> ApplicationInvariantDefinition<Schema, Invariant>
where
    Schema: super::ApplicationSchema,
    Invariant: ApplicationInvariantMarkerIdentity<Schema>,
{
    /// Bind this rule to the index's installed Source scope and physical audience.
    pub fn managed_index_source<
        I: crate::application_query::ApplicationManagedIndexBinding<Schema>,
    >(
        self,
        _index: crate::application_query::ApplicationManagedIndexRef<Schema, I>,
    ) -> Self {
        self.require_managed_index::<I>(true)
    }

    /// Declare a managed index read for an ordinary touched-footprint invariant.
    /// During preparation, select a scope with an entity observed by the planner.
    pub fn managed_index_read<
        I: crate::application_query::ApplicationManagedIndexBinding<Schema>,
    >(
        self,
        _index: crate::application_query::ApplicationManagedIndexRef<Schema, I>,
    ) -> Self {
        self.require_managed_index::<I>(false)
    }

    fn require_managed_index<
        I: crate::application_query::ApplicationManagedIndexBinding<Schema>,
    >(
        mut self,
        dispatches: bool,
    ) -> Self {
        self.managed_indexes
            .push((I::descriptor().meaning().clone(), dispatches));
        self.managed_indexes.sort();
        self.managed_indexes.dedup();
        self
    }
}
