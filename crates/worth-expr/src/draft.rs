//! Untrusted expression drafts from source text or the Rust builder. A draft
//! has no execution entry; only admission reads it.

use super::admission::AdmissionContext;
use super::admitted::{admit, AdmittedExpression};
use super::error::{ExpressionResult, Resource};
use super::functions::ExpressionFunctionCatalog;
use super::profile::{check_limit, AdmissionMeter, ExpressionProfile};
use super::syntax::SyntaxTree;
use super::syntax::{parse_source, SyntaxLimits};
use super::types::{ExpressionSchema, ExpressionType};

/// Unchecked expression syntax. Reading it bounds structure; nothing is
/// typed, resolved, or trusted until admission.
///
/// A draft may be read under a wider profile than it is admitted under;
/// admission re-checks its input size, node count, and depth against the
/// admitting profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionDraft {
    tree: SyntaxTree,
    /// The source bytes the draft was read from, when it came from text.
    source_bytes: Option<u64>,
}

impl ExpressionDraft {
    /// Parses source text under engineering ceilings. Admission re-checks
    /// the draft against the profile it admits under.
    pub fn parse(source: &str) -> ExpressionResult<Self> {
        Self::parse_within(source, &ExpressionProfile::engineering())
    }

    /// Parses source text under `profile`'s source, node, depth and work
    /// ceilings, such as an editor's interactive ceilings for keystrokes.
    pub fn parse_within(source: &str, profile: &ExpressionProfile) -> ExpressionResult<Self> {
        let source_bytes = source.len() as u64;
        check_limit(profile, Resource::SourceBytes, source_bytes)?;
        let limits = SyntaxLimits {
            max_nodes: saturating_u32(profile.limit(Resource::SyntaxNodes)),
            max_depth: u16::try_from(profile.limit(Resource::SyntaxDepth)).unwrap_or(u16::MAX),
        };
        let mut meter = AdmissionMeter::new(profile, Resource::AdmissionWork);
        let tree = parse_source(source, limits, &mut meter)?;
        Ok(Self {
            tree,
            source_bytes: Some(source_bytes),
        })
    }

    /// Admits the draft against operand types, installed functions, and a
    /// resource profile.
    pub fn admit(
        &self,
        schema: &ExpressionSchema,
        catalog: &ExpressionFunctionCatalog,
        profile: ExpressionProfile,
    ) -> ExpressionResult<AdmittedExpression> {
        admit(
            self,
            AdmissionContext {
                schema,
                catalog,
                profile: &profile,
            },
            None,
        )
    }

    /// Admits the draft and requires its result to be `expected`.
    pub fn admit_as(
        &self,
        schema: &ExpressionSchema,
        catalog: &ExpressionFunctionCatalog,
        profile: ExpressionProfile,
        expected: &ExpressionType,
    ) -> ExpressionResult<AdmittedExpression> {
        admit(
            self,
            AdmissionContext {
                schema,
                catalog,
                profile: &profile,
            },
            Some(expected),
        )
    }

    /// Re-checks the structural ceilings the draft was read under against
    /// `profile`, which may be narrower.
    pub(crate) fn check_within(&self, profile: &ExpressionProfile) -> ExpressionResult<()> {
        if let Some(used) = self.source_bytes {
            check_limit(profile, Resource::SourceBytes, used)?;
        }
        check_limit(profile, Resource::SyntaxNodes, self.tree.len() as u64)?;
        let depth = self.tree.root().map_or(0, |root| self.tree.depth(root));
        check_limit(profile, Resource::SyntaxDepth, u64::from(depth))
    }

    pub(crate) fn tree(&self) -> &SyntaxTree {
        &self.tree
    }
}

pub(crate) fn saturating_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
