//! Installed resource profiles. Profiles narrow; they never widen.

use crate::error::{Detail, Error, ExpressionResult, Resource};

const RESOURCE_COUNT: usize = 15;

const RESOURCES: [Resource; RESOURCE_COUNT] = [
    Resource::SourceBytes,
    Resource::SyntaxNodes,
    Resource::SyntaxDepth,
    Resource::CallDepth,
    Resource::AdmissionWork,
    Resource::ExpandedInstructions,
    Resource::CanonicalBytes,
    Resource::SemanticWork,
    Resource::VisitedElements,
    Resource::InputBytes,
    Resource::OutputBytes,
    Resource::ScratchBytes,
    Resource::RetainedConsumptionBytes,
    Resource::BitWidth,
    Resource::CatalogEntries,
];

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

/// Structural ceilings shared by every profile: they bound native recursion.
const SYNTAX_DEPTH: u64 = 64;
const CALL_DEPTH: u64 = 32;
const BIT_WIDTH: u64 = 4096;

/// The admission and evaluation ceilings an owner installs.
///
/// Every phase checks its resources against the installed profile before it
/// allocates or recurses. [`ExpressionProfile::narrowed`] can lower a ceiling;
/// no operation raises one past the profile it started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExpressionProfile {
    limits: [u64; RESOURCE_COUNT],
}

impl ExpressionProfile {
    /// Ceilings for editor and interactive use.
    pub const fn interactive() -> Self {
        Self::from_structure(
            64 * KIB,
            8_192,
            [16_384, 1_000_000, 8 * MIB, MIB, 8 * MIB, 2 * MIB],
        )
    }

    /// Ceilings for batch engineering evaluation.
    pub const fn engineering() -> Self {
        Self::from_structure(
            MIB,
            65_536,
            [
                1_048_576,
                100_000_000,
                256 * MIB,
                64 * MIB,
                64 * MIB,
                64 * MIB,
            ],
        )
    }

    /// Derives admission ceilings from source and node ceilings, then takes the
    /// evaluation ceilings `[visited, work, input, output, scratch, retained]`.
    const fn from_structure(source: u64, nodes: u64, evaluation: [u64; 6]) -> Self {
        let [visited, work, input, output, scratch, retained] = evaluation;
        Self {
            limits: [
                source,
                nodes,
                SYNTAX_DEPTH,
                CALL_DEPTH,
                source + nodes * 256,
                nodes * 8,
                source * 4 + nodes * 128,
                work,
                visited,
                input,
                output,
                scratch,
                retained,
                BIT_WIDTH,
                nodes / 2,
            ],
        }
    }

    /// The ceiling for `resource`.
    pub const fn limit(&self, resource: Resource) -> u64 {
        self.limits[resource_index(resource)]
    }

    /// A copy with `resource` lowered to `limit`.
    ///
    /// Denies a request that would raise the ceiling or set it to zero.
    pub fn narrowed(mut self, resource: Resource, limit: u64) -> Result<Self, Error> {
        let current = self.limit(resource);
        if limit == 0 || limit > current {
            return Err(Error::new(Detail::Bounds(
                "profile limits may only narrow to a nonzero ceiling",
            )));
        }
        self.limits[resource_index(resource)] = limit;
        Ok(self)
    }

    /// The tighter of `self` and `other` for every resource.
    pub(crate) fn meet(&self, other: &Self) -> Self {
        let mut limits = self.limits;
        for (limit, other) in limits.iter_mut().zip(other.limits) {
            *limit = (*limit).min(other);
        }
        Self { limits }
    }

    /// Every resource with its ceiling, in declaration order.
    pub fn limits(&self) -> impl Iterator<Item = (Resource, u64)> + '_ {
        RESOURCES.iter().copied().zip(self.limits.iter().copied())
    }
}

const fn resource_index(resource: Resource) -> usize {
    resource as usize
}

/// A monotone counter against one ceiling.
#[derive(Debug, Clone)]
pub(crate) struct AdmissionMeter {
    resource: Resource,
    limit: u64,
    used: u64,
}

impl AdmissionMeter {
    pub(crate) fn new(profile: &ExpressionProfile, resource: Resource) -> Self {
        Self {
            resource,
            limit: profile.limit(resource),
            used: 0,
        }
    }

    pub(crate) fn charge(&mut self, units: u64) -> ExpressionResult<()> {
        self.used = self.used.saturating_add(units);
        if self.used > self.limit {
            Err(Error::resource(self.resource, self.limit))
        } else {
            Ok(())
        }
    }

    pub(crate) fn used(&self) -> u64 {
        self.used
    }
}

/// Denies `actual` above the profile ceiling for `resource`.
pub(crate) fn check_limit(
    profile: &ExpressionProfile,
    resource: Resource,
    actual: u64,
) -> ExpressionResult<()> {
    let limit = profile.limit(resource);
    if actual > limit {
        Err(Error::resource(resource, limit))
    } else {
        Ok(())
    }
}
