//! Installed resource profiles. Profiles narrow; they never widen.

use crate::error::{Detail, Error, ExpressionResult, Resource};

/// Every resource, in declaration order.
const RESOURCES: [Resource; 15] = [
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
    limits: Limits,
}

/// One ceiling per [`Resource`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Limits {
    source_bytes: u64,
    syntax_nodes: u64,
    syntax_depth: u64,
    call_depth: u64,
    admission_work: u64,
    expanded_instructions: u64,
    canonical_bytes: u64,
    semantic_work: u64,
    visited_elements: u64,
    input_bytes: u64,
    output_bytes: u64,
    scratch_bytes: u64,
    retained_consumption_bytes: u64,
    bit_width: u64,
    catalog_entries: u64,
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
            limits: Limits {
                source_bytes: source,
                syntax_nodes: nodes,
                syntax_depth: SYNTAX_DEPTH,
                call_depth: CALL_DEPTH,
                admission_work: source + nodes * 256,
                expanded_instructions: nodes * 8,
                canonical_bytes: source * 4 + nodes * 128,
                semantic_work: work,
                visited_elements: visited,
                input_bytes: input,
                output_bytes: output,
                scratch_bytes: scratch,
                retained_consumption_bytes: retained,
                bit_width: BIT_WIDTH,
                catalog_entries: nodes / 2,
            },
        }
    }

    /// The ceiling for `resource`.
    pub const fn limit(&self, resource: Resource) -> u64 {
        let limits = &self.limits;
        match resource {
            Resource::SourceBytes => limits.source_bytes,
            Resource::SyntaxNodes => limits.syntax_nodes,
            Resource::SyntaxDepth => limits.syntax_depth,
            Resource::CallDepth => limits.call_depth,
            Resource::AdmissionWork => limits.admission_work,
            Resource::ExpandedInstructions => limits.expanded_instructions,
            Resource::CanonicalBytes => limits.canonical_bytes,
            Resource::SemanticWork => limits.semantic_work,
            Resource::VisitedElements => limits.visited_elements,
            Resource::InputBytes => limits.input_bytes,
            Resource::OutputBytes => limits.output_bytes,
            Resource::ScratchBytes => limits.scratch_bytes,
            Resource::RetainedConsumptionBytes => limits.retained_consumption_bytes,
            Resource::BitWidth => limits.bit_width,
            Resource::CatalogEntries => limits.catalog_entries,
        }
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
        *self.limit_mut(resource) = limit;
        Ok(self)
    }

    /// The tighter of `self` and `other` for every resource.
    pub(crate) fn meet(&self, other: &Self) -> Self {
        let mut met = *self;
        for resource in RESOURCES {
            *met.limit_mut(resource) = self.limit(resource).min(other.limit(resource));
        }
        met
    }

    /// Every resource with its ceiling, in declaration order.
    pub fn limits(&self) -> impl Iterator<Item = (Resource, u64)> + '_ {
        RESOURCES
            .iter()
            .map(|resource| (*resource, self.limit(*resource)))
    }

    fn limit_mut(&mut self, resource: Resource) -> &mut u64 {
        let limits = &mut self.limits;
        match resource {
            Resource::SourceBytes => &mut limits.source_bytes,
            Resource::SyntaxNodes => &mut limits.syntax_nodes,
            Resource::SyntaxDepth => &mut limits.syntax_depth,
            Resource::CallDepth => &mut limits.call_depth,
            Resource::AdmissionWork => &mut limits.admission_work,
            Resource::ExpandedInstructions => &mut limits.expanded_instructions,
            Resource::CanonicalBytes => &mut limits.canonical_bytes,
            Resource::SemanticWork => &mut limits.semantic_work,
            Resource::VisitedElements => &mut limits.visited_elements,
            Resource::InputBytes => &mut limits.input_bytes,
            Resource::OutputBytes => &mut limits.output_bytes,
            Resource::ScratchBytes => &mut limits.scratch_bytes,
            Resource::RetainedConsumptionBytes => &mut limits.retained_consumption_bytes,
            Resource::BitWidth => &mut limits.bit_width,
            Resource::CatalogEntries => &mut limits.catalog_entries,
        }
    }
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
