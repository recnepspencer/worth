//! Naming schemes: the authored namespaces persistent names are minted in.
//! A scheme declares the discriminators its split rule may hand out and the
//! rule by which a group's identity continues when its members regroup.
//! Both are checked when the schema is installed, never at first use.

use std::collections::BTreeSet;

use crate::Error;

/// Which successor of a regrouping keeps a group's identity: the closed
/// three-rule continuity model.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ContinuityRule {
    /// The successor holding the group's anchor member continues it. When
    /// the anchor itself is gone, the least surviving former member (by
    /// name) anchors it instead, so removing the anchor never orphans it.
    #[default]
    Anchor,
    /// The successor sharing the most former members continues it; a tie
    /// goes to the successor whose least member name is smallest.
    Boundary,
    /// The successor the producer tags with the group's own role continues
    /// it; none or several such successors continue nothing.
    ProducerRole,
}

/// One naming scheme.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamingScheme {
    pub(crate) id: u32,
    pub(crate) splits: Option<Vec<u64>>,
    pub(crate) continuity: ContinuityRule,
}

impl NamingScheme {
    /// Scheme `id`: births only, no split rule, [`ContinuityRule::Anchor`].
    pub fn new(id: u32) -> Self {
        Self {
            id,
            splits: None,
            continuity: ContinuityRule::Anchor,
        }
    }

    /// Lets names of this scheme split, each part taking one of
    /// `discriminators`. Installing the schema refuses a repeated
    /// discriminator, or a rule with fewer than two.
    #[must_use]
    pub fn split_into(mut self, discriminators: &[u64]) -> Self {
        self.splits = Some(discriminators.to_vec());
        self
    }

    #[must_use]
    pub fn continuity(mut self, rule: ContinuityRule) -> Self {
        self.continuity = rule;
        self
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    /// Whether a split part may carry `discriminator`.
    pub(crate) fn admits_split(&self, discriminator: u64) -> Result<(), Error> {
        match &self.splits {
            None => Err(Error::Naming("the naming scheme declares no split rule")),
            Some(declared) if declared.contains(&discriminator) => Ok(()),
            Some(_) => Err(Error::Naming(
                "a split part names a discriminator its scheme does not declare",
            )),
        }
    }
}

/// Install-time checks: one declaration per scheme id, and every split
/// rule names at least two distinct discriminators.
pub(crate) fn validate_schemes(schemes: &[NamingScheme]) -> Result<(), Error> {
    let mut ids = BTreeSet::new();
    for scheme in schemes {
        if !ids.insert(scheme.id) {
            return Err(Error::Schema("a naming scheme is declared twice"));
        }
        if let Some(splits) = &scheme.splits {
            let distinct: BTreeSet<_> = splits.iter().collect();
            if distinct.len() != splits.len() {
                return Err(Error::Schema(
                    "a naming scheme's split rule repeats a discriminator",
                ));
            }
            if splits.len() < 2 {
                return Err(Error::Schema(
                    "a naming scheme's split rule is missing discriminators",
                ));
            }
        }
    }
    Ok(())
}
