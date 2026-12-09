//! Declared branch protection: the [`BranchProtection`] a home records on a
//! branch ref when a branch of a declared name or prefix is created.

use std::collections::BTreeSet;

use worth_authz::BranchProtection;

use crate::Error;

/// Which branch names a rule covers.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum BranchPattern {
    /// Exactly this branch, such as `main`.
    Exact(&'static str),
    /// Every branch whose name starts with this prefix, such as `tx/`.
    Prefix(&'static str),
}

impl BranchPattern {
    /// How specifically the pattern matches `branch`: `None` when it does
    /// not, and an exact name above every prefix, a longer prefix above a
    /// shorter one.
    fn specificity(self, branch: &str) -> Option<usize> {
        match self {
            Self::Exact(name) => (name == branch).then_some(usize::MAX),
            Self::Prefix(prefix) => branch.starts_with(prefix).then_some(prefix.len()),
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Exact(text) | Self::Prefix(text) => text,
        }
    }
}

/// The protection every branch matching `pattern` is created with. The
/// protection itself lives in home rows keyed by branch, so undo and
/// checkout never rewind it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BranchRuleDecl {
    pattern: BranchPattern,
    protection: BranchProtection,
}

impl BranchRuleDecl {
    pub const fn new(pattern: BranchPattern, protection: BranchProtection) -> Self {
        Self {
            pattern,
            protection,
        }
    }

    pub const fn pattern(&self) -> BranchPattern {
        self.pattern
    }

    pub const fn protection(&self) -> BranchProtection {
        self.protection
    }
}

/// A declared branch rule; derive it with `#[derive(WorthBranch)]`.
// v2-guard: law-trait
pub trait WorthBranch: 'static {
    const RULE: BranchRuleDecl;
}

/// The protection of `branch` under `rules`: the most specific matching
/// rule's, or [`BranchProtection::open`] when none matches.
pub(crate) fn protection_for(rules: &[BranchRuleDecl], branch: &str) -> BranchProtection {
    rules
        .iter()
        .filter_map(|rule| Some((rule.pattern.specificity(branch)?, rule.protection)))
        .max_by_key(|&(specificity, _)| specificity)
        .map_or_else(BranchProtection::open, |(_, protection)| protection)
}

/// Every pattern is non-empty, free of whitespace and declared once, so the
/// most specific rule for any branch is unique.
pub(crate) fn check_branch_rules(rules: &[BranchRuleDecl]) -> Result<(), Error> {
    let mut seen = BTreeSet::new();
    for rule in rules {
        let text = rule.pattern.text();
        if text.is_empty() || text.chars().any(char::is_whitespace) {
            return Err(Error::invalid(
                text,
                "a branch rule names a non-empty branch or prefix without whitespace",
            ));
        }
        if !seen.insert(rule.pattern) {
            return Err(Error::invalid(
                text,
                "two branch rules cover the same branches; merge their protections into one rule",
            ));
        }
    }
    Ok(())
}
