//! What a home is seen to allow: the only thing the oracle knows.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{
    Ability, AuthChallenge, AuthChallengePolicy, AuthenticatedEvent, Error as AuthzError,
    FreshAuthAdmission, FreshAuthIssuer, FreshAuthRefusal, FreshAuthRequest, FreshAuthenticator,
    GrantTarget, IntentDigest,
};
use worth_home::Home;
use worth_id::{BranchId, EntityId};
use worth_relational::{Error, MAIN};
use worth_value::Timestamp;

use super::authority::{Cast, ABILITIES, SCOPE};

/// What a right is held over, seen by someone acting on a branch.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Over {
    Scope,
    Row,
    Branch,
}

/// Person, the branch acted on, the ability and what it is held over.
pub(super) type Access = BTreeSet<(usize, BranchId, Ability, Over)>;

/// Everything one look at a home shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Seen {
    pub(super) access: Access,
    pub(super) branches: BTreeSet<BranchId>,
    /// The step-ups it no longer takes.
    pub(super) spent: BTreeSet<u64>,
}

/// How many distinct step-ups a run may spend.
pub(super) const STEP_UPS: u64 = 5;
const INTENT: IntentDigest = IntentDigest::new([1; 32]);

struct Device;

impl FreshAuthenticator for Device {
    type Credential = u64;
    fn authenticate(&self, _: FreshAuthRequest<'_>, nonce: &u64) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(
            *nonce,
            Timestamp::from_unix_micros(0),
        ))
    }
}

fn proven(home: &Home, who: EntityId, nonce: u64) -> Result<FreshAuthAdmission, Error> {
    let device = FreshAuthIssuer::new(Device);
    let target = GrantTarget::Scope(SCOPE);
    let proof = device
        .issue(&nonce, who, INTENT, [target])
        .expect("the device vouches for every nonce");
    let policy = AuthChallengePolicy::new(u64::MAX).single_use();
    Ok(policy
        .trusting(&device)
        .admit(
            &proof,
            &AuthChallenge::new(who, INTENT, target),
            home.clock()?,
            |_| false,
        )
        .expect("the proof answers its challenge"))
}

/// Spends step-up `nonce` in a commit on `branch`, answering whether the
/// home took it.
pub(super) fn spend(
    home: &Home,
    (branch, who): (BranchId, EntityId),
    nonce: u64,
) -> Result<bool, Error> {
    let proof = proven(home, who, nonce)?;
    taken(home.act(branch, |tx| tx.spend_fresh_auth(who, INTENT, proof)))
}

fn taken<T>(spent: Result<T, Error>) -> Result<bool, Error> {
    match spent {
        Ok(_) => Ok(true),
        Err(Error::Authz(AuthzError::FreshAuthRefused {
            refusal: FreshAuthRefusal::AlreadySpent,
        })) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Reads all of `home` that a restore must answer for.
pub(super) fn look(home: &Home, cast: &Cast) -> Result<Seen, Error> {
    let branches: BTreeSet<_> = home
        .branches()?
        .into_iter()
        .map(|branch| branch.id)
        .collect();
    let mut access = Access::new();
    for &branch in &branches {
        for (person, who) in cast.people.iter().enumerate() {
            let view = home.view(branch, *who, None)?;
            for ability in ABILITIES {
                let over = [
                    (Over::Scope, GrantTarget::Scope(SCOPE)),
                    (Over::Row, GrantTarget::Entity(cast.row)),
                    (Over::Branch, GrantTarget::Branch(branch)),
                ];
                for (over, target) in over {
                    if view.permits(ability, target)? {
                        access.insert((person, branch, ability, over));
                    }
                }
            }
        }
    }
    let mut spent = BTreeSet::new();
    for nonce in 0..STEP_UPS {
        let proof = proven(home, cast.device_holder, nonce)?;
        let mut tx = home.begin(MAIN, None)?;
        if !taken(tx.spend_fresh_auth(cast.device_holder, INTENT, proof))? {
            spent.insert(nonce);
        }
    }
    Ok(Seen {
        access,
        branches,
        spent,
    })
}

/// What the home showed at every log position so far.
#[derive(Default)]
pub(super) struct Sightings {
    seen: BTreeMap<u64, Seen>,
    /// Positions first sighted after a change of authority was tried.
    changed: BTreeSet<u64>,
}

impl Sightings {
    /// Records what the home shows now that `lsn` is its last record, with
    /// a change of authority tried since the previous sighting or not. The
    /// records in between hold at most one change, and every other one only
    /// opens the home, so each position shows the same, save an incarnation
    /// deferred ahead of the change ([`Self::opened_after`]).
    pub(super) fn record(&mut self, lsn: u64, seen: &Seen, tried: bool) {
        let last = self.seen.last_key_value();
        let next = last.map_or(lsn, |(last, _)| last + 1);
        for position in next..=lsn {
            self.seen.insert(position, seen.clone());
        }
        if tried {
            self.changed.insert(next);
        }
    }

    /// The incarnation a clean open after `at` deferred to its first write
    /// precedes that write's change, so it shows what `at` showed. Left to
    /// the next sighting when `at` itself was never sighted.
    pub(super) fn opened_after(&mut self, at: u64) {
        if let Some((&last, seen)) = self.seen.last_key_value()
            && last == at
        {
            let seen = seen.clone();
            self.seen.insert(at + 1, seen);
        }
    }

    pub(super) fn at(&self, lsn: u64) -> &Seen {
        &self.seen[&lsn]
    }

    /// The most `end` may still allow on the branches `point` had.
    ///
    /// A branch deleted in between is data the point brings back, so it
    /// answers for what was last allowed there. That stands for `end` only
    /// while no authority changed after it: somebody who left a group and
    /// returned once the branch was gone has lost nothing.
    pub(super) fn left(&self, point: u64, end: u64) -> Access {
        let mut left = Access::new();
        for branch in &self.at(point).branches {
            let (last, seen) = self
                .seen
                .range(point..=end)
                .rev()
                .find(|(_, seen)| seen.branches.contains(branch))
                .expect("the point itself has the branch");
            let changed = self.changed.range(..=end).next_back();
            let stands = changed.is_none_or(|changed| changed <= last);
            let bound = if stands { seen } else { self.at(point) };
            left.extend(bound.access.iter().filter(|right| right.1 == *branch));
        }
        left
    }
}
