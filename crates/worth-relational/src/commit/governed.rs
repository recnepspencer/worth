//! What the target branch's policy decides as a commit seals, and the
//! account the commit records of it. Every gate of the policy the branch's
//! protection names is decided over the sealed rows through the tracked
//! draft, against the rows the commit began on; a refused gate passes only for a principal holding its bypass
//! ability on the branch then, and every gate so bypassed is recorded on
//! the commit, as are the approvers a merge counted and the commit a
//! replay replays. A commit bound to a principal always records an
//! account: the caller's, else one the spine writes.

use worth_authz::{Ability, AbilityId, Audience, Authorizer, Bypass, GateId};
use worth_id::{CommitId, EntityId};

use super::tx::Tx;
use crate::constraints::{refused_gates, Moved};
use crate::git::CommitMeta;
use crate::lifecycle::Transition;
use crate::rows::RowKey;
use crate::schema::{GateLanding, RefMove};
use crate::Error;

/// The governance a commit carries beyond its rows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Governed {
    /// The principal a movement is made for when its transaction binds no
    /// actor (a merge's), judged at the instant the movement was admitted.
    pub(crate) mover: Option<Audience>,
    /// For a merge: the source head and every base it lands from.
    pub(crate) landing: Option<(CommitId, Vec<CommitId>)>,
    /// The commit a pick or revert replays.
    pub(crate) replayed_from: Option<CommitId>,
    /// The approvers whose recorded approvals counted for a merge.
    pub(crate) approvers: Vec<EntityId>,
    /// The gates and approval rules the mover bypassed.
    pub(crate) bypassed: Vec<GateId>,
    /// Every escalated manual row the merge's resolutions resolved whose
    /// field names the ability its resolution needs.
    pub(crate) resolved: Vec<(RowKey, AbilityId)>,
}

impl Tx {
    /// The principal this commit is made for: its bound actor, else the
    /// mover a merge names, else the principal a program transition was
    /// authorized for.
    fn principal(&self) -> Option<Audience> {
        self.actor.or(self.governed.mover).or(self.observer)
    }

    /// The movement the target's gates decide, made by the commit's
    /// principal.
    fn landing(&self) -> GateLanding {
        let (movement, source_head, bases) = match &self.governed.landing {
            Some((head, bases)) => (RefMove::Merge, Some(*head), bases.clone()),
            None if self.transition == Transition::Revert => (RefMove::Revert, None, Vec::new()),
            None => (RefMove::Commit, None, Vec::new()),
        };
        GateLanding {
            target: self.branch,
            movement,
            actor: self.principal().map(|audience| audience.principal()),
            source_head,
            bases,
        }
    }

    /// Decides every gate of the policy the branch's protection names over
    /// the sealed rows, reading that protection and every bypass right
    /// through the tracked drafts. Refused at the first gate neither held
    /// nor bypassable by the commit's principal; a protection naming a
    /// policy the program does not declare refuses outright.
    pub(super) fn check_policy(&mut self) -> Result<(), Error> {
        let (branch, sharing) = (self.branch, self.reference.sharing);
        let protection = self.with_facts(|facts| facts.protection(branch, sharing.protection()))?;
        let schema = self.schema.clone();
        let Some(policy) = schema.branch_policy(protection.policy())? else {
            return Ok(());
        };
        let landing = self.landing();
        let refused = refused_gates(policy, &landing, &mut self.rows, Moved::of_draft)?;
        let mut bypassed = Vec::with_capacity(refused.len());
        for (gate, bypass) in refused {
            match bypass {
                Bypass::By(ability) if self.may_bypass(Ability::Custom(ability))? => {
                    bypassed.push(gate);
                }
                Bypass::By(_) | Bypass::Never => return Err(Error::GateRefused { gate }),
            }
        }
        self.governed.bypassed.extend(bypassed);
        Ok(())
    }

    /// Whether the commit's principal holds `ability` on its branch now,
    /// from facts read through the tracked drafts: a grant or a break-glass
    /// elevation revoked or lapsed meanwhile refuses the bypass at the
    /// fence.
    fn may_bypass(&mut self, ability: Ability) -> Result<bool, Error> {
        let Some(principal) = self.principal() else {
            return Ok(false);
        };
        let (policy, branch) = (self.schema.policy().clone(), self.branch);
        self.with_facts(|facts| {
            let access = Authorizer::new(facts, &policy).access(principal)?;
            Ok::<_, Error>(access.check_branch(ability, branch).is_allowed())
        })?
    }

    /// The account the commit records: the caller's, else, for a commit
    /// bound to a principal, one the spine writes; with the governance the
    /// spine decided written over whatever the caller put there.
    pub(crate) fn account(&mut self) -> Option<CommitMeta> {
        let principal = self.principal();
        let mut meta = self.meta.take().or_else(|| {
            principal.map(|principal| CommitMeta::new(principal.principal(), principal.at(), ""))
        })?;
        let governed = std::mem::take(&mut self.governed);
        meta.replayed_from = governed.replayed_from;
        meta.approvers = governed.approvers;
        meta.bypassed = governed.bypassed;
        Some(meta)
    }
}
