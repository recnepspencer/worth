//! Untrusted expression drafts from source text or the Rust builder. A draft
//! has no execution entry; only admission reads it, through
//! [`ExpressionDraft::admit`].

use super::error::{ExpressionResult, Resource};
use super::profile::{check_limit, AdmissionMeter, ExpressionProfile};
use super::syntax::{parse_source, SyntaxLimits};
use super::syntax::{SyntaxNode, SyntaxTree};
use super::width::usize_to_u64;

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
        let source_bytes = usize_to_u64(source.len());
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

    /// Direct field names on a free operand, before type checking. A caller
    /// can project a record schema before admission. Only the admitted
    /// expression decides whether the operand was also used whole.
    pub fn projected_fields(
        &self,
        operand: &str,
    ) -> ExpressionResult<std::collections::BTreeSet<&str>> {
        let mut fields = std::collections::BTreeSet::new();
        let mut pending: Vec<_> = self.tree.root().into_iter().collect();
        while let Some(id) = pending.pop() {
            let node = self.tree.node(id)?;
            if let SyntaxNode::Field { base, field } = node
                && let SyntaxNode::Name(name) = self.tree.node(*base)?
                && name.single() == Some(operand)
            {
                fields.insert(field.as_ref());
            }
            // The binder shadows the operand in its body only.
            if let SyntaxNode::Let { binder, value, .. }
            | SyntaxNode::Comprehension {
                binder,
                base: value,
                ..
            } = node
                && binder.as_ref() == operand
            {
                pending.push(*value);
            } else {
                pending.extend(node.children());
            }
        }
        Ok(fields)
    }

    /// Re-checks the structural ceilings the draft was read under against
    /// `profile`, which may be narrower.
    pub(crate) fn check_within(&self, profile: &ExpressionProfile) -> ExpressionResult<()> {
        if let Some(used) = self.source_bytes {
            check_limit(profile, Resource::SourceBytes, used)?;
        }
        check_limit(
            profile,
            Resource::SyntaxNodes,
            usize_to_u64(self.tree.len()),
        )?;
        let depth = self.tree.depth();
        check_limit(profile, Resource::SyntaxDepth, u64::from(depth))
    }

    pub(crate) fn tree(&self) -> &SyntaxTree {
        &self.tree
    }
}

fn saturating_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
