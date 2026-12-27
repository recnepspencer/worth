//! Invariant rollout: the canonical digest of a program's declared row
//! rules, and how a home treats a branch whose rows were last checked
//! against another set.

use crate::{CoDisclosure, FollowHop, InvariantFollow, InvariantReads, UniqueDecl};
use std::collections::BTreeSet;
use worth_id::{derive, usize_to_u64, Derivation, Domain, SchemaAspectId};

/// The canonical SHA-256 digest of a program's declared row rules: every
/// invariant (name, table, the aspects it reads, its owner edge and the
/// relations it follows with what it reads there), unique
/// constraint, exclusive group, isolated aspect and co-disclosure class,
/// each framed and sorted, so the same rules declared in any order name
/// the same set.
///
/// A commit carries the set its rows were checked against; a branch is
/// reconciled to the home's program when its head carries the program's
/// set, or [`InvariantSetDigest::VACUOUS`], which the empty root commit
/// carries: no rows break any rule.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InvariantSetDigest([u8; 32]);

impl InvariantSetDigest {
    /// The set an empty history holds: it satisfies every program's rules.
    pub const VACUOUS: Self = Self([0; 32]);
    /// A branch with pending writes under mixed rule sets: covers no program.
    pub const UNRECONCILED: Self = Self([0xff; 32]);

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }

    /// Whether rows checked against `self` are known to keep `target`'s
    /// rules: the same set, or an empty history.
    pub fn covers(self, target: Self) -> bool {
        self != Self::UNRECONCILED && (self == target || self == Self::VACUOUS)
    }
}

/// How a home treats a branch not yet reconciled to its program's rules.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RolloutPosture {
    /// New and edited rows meet the program's rules at once; rows the
    /// branch has not touched stay readable until it is reconciled.
    #[default]
    Ratchet,
    /// Writes to the branch are refused with
    /// `BranchNeedsReconciliation`
    /// until it is reconciled.
    Strict,
}

impl InvariantReads<'_> {
    /// Frame the rule's inputs in declaration order.
    pub fn digest(&self, name: &str) -> [u8; 32] {
        if let Some(inputs) = self.changes {
            return change_digest(name, inputs);
        }
        let reads: Vec<u8> = (self.reads.iter())
            .flat_map(|aspect| aspect.get().to_le_bytes())
            .collect();
        let owner: Vec<u8> = (self.owner.iter())
            .flat_map(|owner| [owner.relation, owner.parent.get()])
            .flat_map(u32::to_le_bytes)
            .collect();
        let follows: Vec<u8> = (self.follows.iter())
            .flat_map(follow_words)
            .flat_map(u32::to_le_bytes)
            .collect();
        let table = self.table.get().to_le_bytes();
        let mut parts: Vec<&[u8]> = vec![b"invariant", name.as_bytes(), &table, &reads, &owner];
        // A rule that follows nothing names the set it always named.
        if !follows.is_empty() {
            parts.push(&follows);
        }
        derive(Domain::InvariantSet, &parts)
    }
}

impl InvariantSetDigest {
    /// Combine installed invariants with the schema's other row rules.
    pub fn of(
        mut rules: BTreeSet<[u8; 32]>,
        unique: &[UniqueDecl],
        one_of: &[Vec<SchemaAspectId>],
        isolated: &[SchemaAspectId],
        classes: &CoDisclosure,
    ) -> Self {
        for unique in unique {
            rules.insert(derive(
                Domain::InvariantSet,
                &[
                    b"unique",
                    &unique.aspect.get().to_le_bytes(),
                    &usize_to_u64(unique.field).to_le_bytes(),
                    &[u8::from(unique.global)],
                ],
            ));
        }
        for group in one_of {
            let members: BTreeSet<u32> = group.iter().map(|aspect| aspect.get()).collect();
            let bytes: Vec<u8> = members.iter().flat_map(|id| id.to_le_bytes()).collect();
            rules.insert(derive(Domain::InvariantSet, &[b"one-of", &bytes]));
        }
        // An isolated aspect is a row rule too: rows written before it was
        // isolated are checked when their branch reconciles.
        for aspect in isolated {
            rules.insert(derive(
                Domain::InvariantSet,
                &[b"isolated", &aspect.get().to_le_bytes()],
            ));
        }
        // A class is a row rule too: rows placed before it was declared, and
        // grants made on its children, are checked when their branch
        // reconciles. A schema of no class names the set it always named.
        for (child, class) in classes.children() {
            let fields = [child.get(), class.owner.get(), class.via].map(u32::to_le_bytes);
            rules.insert(derive(
                Domain::InvariantSet,
                &[b"co-disclosed", &fields[0], &fields[1], &fields[2]],
            ));
        }
        let set = rules
            .iter()
            .fold(Derivation::new(Domain::InvariantSet), |set, rule| {
                set.fixed(rule)
            })
            .u64(usize_to_u64(rules.len()))
            .finish();
        Self(set)
    }
}

fn change_digest(name: &str, inputs: &super::ChangeInputs) -> [u8; 32] {
    let mut hash = Derivation::new(Domain::InvariantSet)
        .framed(b"changes")
        .framed(name.as_bytes());
    // Distinguish triggers from permitted reads, retaining the
    // declared slot order inside each canonical table entry.
    for tables in [&inputs.watched, &inputs.reads] {
        hash = hash.u64(usize_to_u64(tables.len()));
        for (table, fields) in tables {
            hash = hash
                .fixed(&table.get().to_le_bytes())
                .u64(usize_to_u64(fields.len()));
            for field in fields {
                hash = hash.fixed(&field.get().to_le_bytes());
            }
        }
    }
    for (kind, (from, to)) in &inputs.links {
        hash = hash
            .fixed(&kind.to_le_bytes())
            .fixed(&from.get().to_le_bytes())
            .fixed(&to.get().to_le_bytes());
    }
    hash.finish()
}

/// The words naming one followed path, self-delimiting: the first hop's
/// relation, a word holding its direction in bit 0 and the hops after it
/// above, the first hop's table, then each later hop's relation, direction
/// and table, then the reads. A one-hop path names what a one-hop follow
/// always named.
fn follow_words(follow: &InvariantFollow) -> Vec<u32> {
    let out = |hop: &FollowHop| u32::from(hop.direction == crate::EdgeDirection::Out);
    let mut words = Vec::new();
    let later = u32::try_from(follow.hops.len().saturating_sub(1)).unwrap_or(u32::MAX);
    for (at, hop) in follow.hops.iter().enumerate() {
        let direction = match at {
            0 => out(hop) | later.saturating_mul(2),
            _ => out(hop),
        };
        words.extend([hop.relation, direction, hop.table.get()]);
    }
    words.push(u32::try_from(follow.reads.len()).unwrap_or(u32::MAX));
    words.extend(follow.reads.iter().map(|aspect| aspect.get()));
    words
}
