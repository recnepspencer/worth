//! The names a branch policy is built from: the policy itself, each of
//! its quality gates and approval rules, and how one of them may be
//! bypassed. A branch's protection names its policy by id; what the
//! policy holds is declared by the program and decided by the spine.

use std::fmt;

use crate::facts::AbilityId;

/// A branch policy, by the digest of its declared name. A protection
/// naming a policy the program does not declare refuses every movement of
/// its branch: an unknown policy never reads as no policy.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BranchPolicyId(u32);

impl BranchPolicyId {
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// One quality gate of a branch policy, by the digest of its name.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct GateId(u32);

impl GateId {
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for GateId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "gate#{:08x}", self.0)
    }
}

/// One approval rule of a branch policy, by the digest of its name.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RuleId(u32);

impl RuleId {
    pub const fn new(id: u32) -> Self {
        Self(id)
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for RuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "rule#{:08x}", self.0)
    }
}

/// Who may land a movement a gate or an approval rule refuses.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Bypass {
    /// Nobody: not an administrator, not an emergency elevation.
    #[default]
    Never,
    /// A principal holding this domain ability on the target branch, as a
    /// grant or an audited break-glass elevation gives it. Every bypass is
    /// recorded on the commit that lands it.
    By(AbilityId),
}
