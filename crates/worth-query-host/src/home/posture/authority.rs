//! The authority the front door has written, as lanes: each principal or
//! group's own rows (its status, its memberships and the grants it holds),
//! its grants on one branch, one branch's protection, and a global lane
//! for an authority change whose subject the ledger cannot name. Every
//! lane carries an epoch that moves with each change to it, so a
//! principal's posture folds only the lanes that can decide what it sees.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{Grant, GrantTarget};
use worth_id::{BranchId, Derivation, Domain, EntityId, HomeId};
use worth_value::Timestamp;

/// One lane of authority.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Lane {
    /// A change whose subject is unknown: it moves every posture.
    Global,
    /// A subject's status, memberships and grants on entities or scopes.
    Subject(EntityId),
    /// A subject's grants on one branch.
    SubjectOn(EntityId, BranchId),
    /// One branch's protection.
    Branch(BranchId),
}

/// The lane `subject`'s grant on `target` belongs to.
fn lane_of(subject: EntityId, target: GrantTarget) -> Lane {
    match target {
        GrantTarget::Branch(branch) => Lane::SubjectOn(subject, branch),
        GrantTarget::Entity(_) | GrantTarget::Scope(_) => Lane::Subject(subject),
    }
}

/// Where one lane stands: a hash chain over its changes, and the window
/// boundaries of its grants already reached when it last moved and those
/// still ahead.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Epoch {
    pub(super) digest: [u8; 32],
    pub(super) changes: u64,
    pub(super) passed: u64,
    pub(super) ahead: Vec<Timestamp>,
}

impl Epoch {
    fn advanced(previous: Option<&Self>, now: Timestamp, boundaries: &[Timestamp]) -> Self {
        let (digest, changes, passed, ahead) = match previous {
            Some(epoch) => (epoch.digest, epoch.changes, epoch.passed, &epoch.ahead[..]),
            None => ([0; 32], 0, 0, &[][..]),
        };
        let changes = changes.saturating_add(1);
        let (reached, ahead): (Vec<Timestamp>, Vec<Timestamp>) =
            (ahead.iter().chain(boundaries)).partition(|boundary| **boundary <= now);
        Self {
            digest: Derivation::new(Domain::Disclosure)
                .framed(b"worth.host.posture.lane")
                .fixed(&digest)
                .u64(changes)
                .finish(),
            changes,
            passed: passed.saturating_add(worth_id::usize_to_u64(reached.len())),
            ahead,
        }
    }

    /// How many window boundaries stand reached at `now`.
    fn reached(&self, now: Timestamp) -> u64 {
        let ahead = self.ahead.iter().filter(|boundary| **boundary <= now);
        self.passed
            .saturating_add(worth_id::usize_to_u64(ahead.count()))
    }
}

/// Who holds one grant, and the grant it is delegated from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Holding {
    pub(super) subject: EntityId,
    pub(super) parent: Option<EntityId>,
}

/// One authority write, as the ledger needs to know it.
pub(crate) enum AuthorityChange<'g> {
    /// A principal registered, activated or deactivated.
    Principal(EntityId),
    /// `member` joined or left `group`.
    Membership {
        member: EntityId,
        group: EntityId,
        joined: bool,
    },
    Grant(&'g Grant),
    Revoke(GrantTarget, EntityId),
    /// A branch's protection changed.
    Protection(BranchId),
}

/// Every lane, membership and grant holding the front door wrote.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Authority {
    pub(super) lanes: BTreeMap<Lane, Epoch>,
    /// Member to the groups it belongs to directly.
    pub(super) groups: BTreeMap<EntityId, BTreeSet<EntityId>>,
    pub(super) holdings: BTreeMap<(EntityId, GrantTarget), Holding>,
}

impl Authority {
    /// The authority after `change` at `now`.
    pub(super) fn applied(&self, change: &AuthorityChange<'_>, now: Timestamp) -> Self {
        let mut next = self.clone();
        let mut moved = Vec::new();
        let mut boundaries = Vec::new();
        let mut installs = None;
        match *change {
            AuthorityChange::Principal(principal) => moved.push(Lane::Subject(principal)),
            AuthorityChange::Membership {
                member,
                group,
                joined,
            } => {
                let groups = next.groups.entry(member).or_default();
                match joined {
                    true => drop(groups.insert(group)),
                    false => drop(groups.remove(&group)),
                }
                if groups.is_empty() {
                    next.groups.remove(&member);
                }
                moved.push(Lane::Subject(member));
            }
            AuthorityChange::Grant(grant) => {
                let holding = Holding {
                    subject: grant.subject(),
                    parent: grant.parent_grant(),
                };
                let key = (grant.id(), grant.target());
                if let Some(replaced) = next.holdings.insert(key, holding) {
                    moved.push(lane_of(replaced.subject, grant.target()));
                }
                let lane = lane_of(grant.subject(), grant.target());
                moved.push(lane);
                installs = Some(lane);
                boundaries.extend(
                    [grant.valid_from(), grant.expires_at()]
                        .into_iter()
                        .flatten(),
                );
            }
            AuthorityChange::Revoke(target, grant) => {
                moved.push(match next.holdings.remove(&(grant, target)) {
                    Some(holding) => lane_of(holding.subject, target),
                    None => Lane::Global,
                });
            }
            AuthorityChange::Protection(branch) => moved.push(Lane::Branch(branch)),
        }
        moved.sort();
        moved.dedup();
        for lane in moved {
            let window = match installs == Some(lane) {
                true => &boundaries[..],
                false => &[],
            };
            let epoch = Epoch::advanced(next.lanes.get(&lane), now, window);
            next.lanes.insert(lane, epoch);
        }
        next
    }

    /// Every subject whose authority can decide what `principal` sees:
    /// itself, the groups it belongs to transitively, and the holders of
    /// every grant one of those holds a grant delegated from, with theirs.
    fn reach(&self, principal: EntityId) -> BTreeSet<EntityId> {
        let mut reached = BTreeSet::new();
        let mut queue = vec![principal];
        while let Some(subject) = queue.pop() {
            if !reached.insert(subject) {
                continue;
            }
            queue.extend(self.groups.get(&subject).into_iter().flatten().copied());
            let parents = (self.holdings.values())
                .filter(|holding| holding.subject == subject)
                .filter_map(|holding| holding.parent);
            for parent in parents.collect::<BTreeSet<_>>() {
                let holders = (self.holdings.iter())
                    .filter(|((grant, _), _)| *grant == parent)
                    .map(|(_, holding)| holding.subject);
                queue.extend(holders);
            }
        }
        reached
    }

    /// `principal`'s posture on `branch` at `now` in `home`.
    pub(super) fn posture(
        &self,
        home: HomeId,
        principal: EntityId,
        branch: BranchId,
        now: Timestamp,
    ) -> [u8; 32] {
        let subjects = self.reach(principal).into_iter();
        let lanes =
            [Lane::Global, Lane::Branch(branch)]
                .into_iter()
                .chain(subjects.flat_map(|subject| {
                    [Lane::Subject(subject), Lane::SubjectOn(subject, branch)]
                }));
        let head = Derivation::new(Domain::Disclosure)
            .framed(b"worth.host.posture")
            .fixed(&home.to_bytes())
            .fixed(&principal.to_le_bytes())
            .u64(branch.get());
        lanes
            .fold(head, |hash, lane| {
                let hash = hash.fixed(&lane_bytes(lane));
                match self.lanes.get(&lane) {
                    Some(epoch) => hash.u64(1).fixed(&epoch.digest).u64(epoch.reached(now)),
                    None => hash.u64(0),
                }
            })
            .finish()
    }
}

/// The bytes a lane is named by: its kind, subject and branch.
pub(super) const LANE_BYTES: usize = 1 + EntityId::WIRE_BYTES + 8;

pub(super) fn lane_bytes(lane: Lane) -> [u8; LANE_BYTES] {
    let (tag, subject, branch) = match lane {
        Lane::Global => (0, None, 0),
        Lane::Subject(subject) => (1, Some(subject), 0),
        Lane::SubjectOn(subject, branch) => (2, Some(subject), branch.get()),
        Lane::Branch(branch) => (3, None, branch.get()),
    };
    let mut bytes = [0; LANE_BYTES];
    bytes[0] = tag;
    if let Some(subject) = subject {
        bytes[1..=EntityId::WIRE_BYTES].copy_from_slice(&subject.to_le_bytes());
    }
    bytes[1 + EntityId::WIRE_BYTES..].copy_from_slice(&branch.to_le_bytes());
    bytes
}

/// The lane `bytes` name; `None` when they name none.
pub(super) fn lane_from(bytes: &[u8]) -> Option<Lane> {
    let bytes: [u8; LANE_BYTES] = bytes.try_into().ok()?;
    let (tag, rest) = bytes.split_first()?;
    let (subject, branch) = rest.split_at(EntityId::WIRE_BYTES);
    let subject = EntityId::from_le_bytes(subject.try_into().ok()?);
    let branch = BranchId::new(u64::from_le_bytes(branch.try_into().ok()?));
    let lane = match tag {
        0 => Lane::Global,
        1 => Lane::Subject(subject),
        2 => Lane::SubjectOn(subject, branch),
        3 => Lane::Branch(branch),
        _ => return None,
    };
    (lane_bytes(lane) == bytes).then_some(lane)
}
