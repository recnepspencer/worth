//! What the target branch's policy decides as a commit seals, and the
//! account the commit records of it. Every gate of the policy the branch's
//! protection names is decided over the sealed rows through the tracked
//! draft, against the rows the commit began on; a refused gate passes only for a principal holding its bypass
//! ability on the branch then, and every gate so bypassed is recorded on
//! the commit, as are the approvers a merge counted and the commit a
//! replay replays. A commit bound to a principal always records an
//! account: the caller's, else one the spine writes.

use std::collections::BTreeSet;

use worth_authz::{
    Ability, AbilityId, ActionApprovalRequest, Audience, AuthorSet, Authorizer,
    BranchAuthorization, Bypass, FactReader, GateId, PublicationEdits, QuorumExpr, RebacPolicy,
    RowRef, RuleId,
};
use worth_id::{CommitId, EntityId};

use super::tx::Tx;
use crate::constraints::{refused_gates, Moved};
use crate::git::{Attribution, CommitMeta, Transfer};
use crate::lifecycle::Transition;
use crate::rows::{LoggedWrite, RowKey, RowSpace};
use crate::schema::{ApprovalDecl, GateLanding, RefMove};
use crate::Error;

/// The immutable evidence from the action's tracked snapshot. The
/// principal grants that count are decided again at the seal instant.
#[derive(Clone, Debug)]
pub(crate) struct ActionQuorum {
    pub(crate) row: RowRef,
    pub(crate) rule: ApprovalDecl,
    pub(crate) candidates: Vec<EntityId>,
    pub(crate) authors: AuthorSet,
}

/// The governance a commit carries beyond its rows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Governed {
    /// For a merge: the source head, every base it lands from and the
    /// refs published in its frame.
    pub(crate) landing: Option<(CommitId, Vec<CommitId>, PublicationEdits)>,
    /// The commit a pick or revert replays.
    pub(crate) replayed_from: Option<CommitId>,
    /// Purpose scopes the refusal only. It never authorizes a write.
    pub(crate) gate_purpose: Option<worth_authz::PurposeId>,
    pub(crate) counters: Option<Box<Transfer>>,
    pub(crate) action: Option<Box<ActionQuorum>>,
    /// The approvers counted for the action or merge.
    pub(crate) approvers: Vec<EntityId>,
    /// The gates and approval rules the mover bypassed.
    pub(crate) bypassed: Vec<GateId>,
    /// Every escalated manual row the merge's resolutions resolved whose
    /// field names the ability its resolution needs.
    pub(crate) resolved: Vec<(RowKey, AbilityId)>,
    /// Names and edge rows covered by split decisions at merge landing.
    pub(crate) decided: BTreeSet<RowKey>,
}

impl Tx {
    /// The principal this commit is made for: its bound actor, else the
    /// mover a merge names, else the principal a program transition was
    /// authorized for.
    fn principal(&self) -> Option<Audience> {
        self.authority.account_principal()
    }

    pub fn set_gate_purpose(&mut self, purpose: Option<worth_authz::PurposeId>) {
        self.governed.gate_purpose = purpose;
    }

    /// Home fences a refusal against the same root and principal used at seal.
    pub fn gate_audience(&self) -> Option<Audience> {
        self.principal()
            .filter(|_| self.schema.has_gates())
            .map(|actor| actor.with_purpose(self.governed.gate_purpose.or(actor.purpose())))
    }

    /// The movement the target's gates decide, made by the commit's
    /// principal.
    fn landing(&self) -> GateLanding {
        let (movement, source_head, bases, edits) = match self.governed.landing.clone() {
            Some((head, bases, edits)) => (RefMove::Merge, Some(head), bases, edits),
            None => {
                let movement = match self.transition == Transition::Revert {
                    true => RefMove::Revert,
                    false => RefMove::Commit,
                };
                (movement, None, Vec::new(), PublicationEdits::default())
            }
        };
        GateLanding {
            target: self.branch,
            movement,
            actor: self.principal().map(|audience| audience.principal()),
            source_head,
            bases,
            edits,
        }
    }

    /// Decides every gate of the policy the branch's protection names over
    /// the sealed rows, reading that protection and every bypass right
    /// through the tracked drafts. Names only the first disclosed gate the
    /// mover cannot bypass. A protection naming a
    /// policy the program does not declare refuses outright.
    pub(super) fn check_policy(
        &mut self,
        snapshot: &crate::git::Snapshot,
        work: &worth_exec::Work,
        disclose: Option<&crate::constraints::GateDisclosure<'_>>,
    ) -> Result<(), Error> {
        let (branch, sharing) = (self.branch, self.reference.sharing);
        let protection = self.with_facts(|facts| facts.protection(branch, sharing.protection()))?;
        let schema = self.schema.clone();
        let Some(policy) = schema.branch_policy(protection.policy())? else {
            return Ok(());
        };
        let landing = self.landing();
        let indexes = crate::constraints::RuleIndexes {
            schema: &schema,
            candidate: &snapshot.indexes,
            work,
            fence: Some((&self.indexes, self.probes.get_mut())),
        };
        let refused = refused_gates(
            policy,
            &landing,
            &mut self.rows,
            Moved::of_draft,
            indexes,
            (disclose, &snapshot.rows),
        )?;
        let mut bypassed = Vec::with_capacity(refused.len());
        let mut hidden = false;
        for (gate, bypass, refusal) in refused {
            match bypass {
                Bypass::By(ability) if self.may_bypass(Ability::Custom(ability))? => {
                    bypassed.push(gate);
                }
                Bypass::By(_) | Bypass::Never => {
                    if let Some(shown) = refusal {
                        return Err(Error::GateRefused {
                            gate,
                            reason: shown.reason,
                            subject: shown.subject,
                        });
                    }
                    hidden = true;
                }
            }
        }
        if hidden {
            return Err(crate::constraints::unreadable(branch));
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
    pub(crate) fn account(
        &mut self,
        after: &RowSpace,
        writes: &[LoggedWrite],
    ) -> Result<Attribution, Error> {
        let principal = self.principal();
        let mut account = self.meta.take().or_else(|| {
            principal.map(|principal| CommitMeta::new(principal.principal(), principal.at(), ""))
        });
        let governed = std::mem::take(&mut self.governed);
        if let Some(meta) = &mut account {
            meta.replayed_from = governed.replayed_from;
            meta.approvers = governed.approvers;
            meta.bypassed = governed.bypassed;
        }
        let counters = match governed.counters {
            Some(transfer) => transfer.finish(&self.schema, self.rows.base(), after, writes)?,
            None => Vec::new(),
        };
        Ok(Attribution::new(account, counters))
    }
    /// The same tally before user writes and when the commit seals.
    /// An expired grant can change the tally even without a row change.
    pub(crate) fn decide_action_quorum(&mut self, quorum: &ActionQuorum) -> Result<(), Error> {
        let actor =
            (self.authority.write_actor()).ok_or(Error::Schema("an action needs an actor"))?;
        let auth = BranchAuthorization::all_from(self.schema.policy().clone());
        let (approvers, bypassed) = self.with_facts(|facts| {
            with_bypass(&[&quorum.rule], (facts, auth.policy(), actor), |rules| {
                let request = ActionApprovalRequest::new(
                    actor,
                    quorum.row,
                    &quorum.candidates,
                    &quorum.authors,
                    rules,
                );
                Ok(auth.require_quorum(facts, &request)?)
            })
        })??;
        for &approver in &approvers {
            let voter = Audience::new(approver, actor.branch(), actor.at());
            self.observations.validity.grant(&self.base, voter)?;
        }
        self.governed.approvers = approvers;
        self.governed.bypassed = bypassed;
        Ok(())
    }
}

/// Retry admission without an unmet rule only when the actor holds
/// its branch bypass ability. Every skipped rule goes on the commit.
pub fn with_bypass<A>(
    rules: &[&ApprovalDecl],
    (facts, policy, actor): (&dyn FactReader, &RebacPolicy, Audience),
    mut admit: impl FnMut(&[(RuleId, QuorumExpr)]) -> Result<A, Error>,
) -> Result<(A, Vec<GateId>), Error> {
    let mut demanded: Vec<_> = rules
        .iter()
        .map(|rule| (rule.id(), rule.quorum()))
        .collect();
    let mut bypassed = Vec::new();
    loop {
        let unmet = match admit(&demanded) {
            Ok(admitted) => return Ok((admitted, bypassed)),
            Err(Error::Authz(worth_authz::Error::QuorumUnmet { rule, .. })) => rule,
            Err(error) => return Err(error),
        };
        require_bypass(rules, facts, policy, actor, unmet)?;
        demanded.retain(|(rule, _)| *rule != unmet);
        bypassed.push(GateId::new(unmet.get()));
    }
}

fn require_bypass(
    rules: &[&ApprovalDecl],
    facts: &dyn FactReader,
    policy: &RebacPolicy,
    actor: Audience,
    unmet: RuleId,
) -> Result<(), Error> {
    let bypass = rules
        .iter()
        .find(|decl| decl.id() == unmet)
        .map_or(Bypass::Never, |decl| decl.bypass());
    let Bypass::By(ability) = bypass else {
        return Err(worth_authz::Error::QuorumUnmet {
            branch: actor.branch(),
            rule: unmet,
        }
        .into());
    };
    let access = Authorizer::new(facts, policy).access(actor)?;
    if !access
        .check_branch(Ability::Custom(ability), actor.branch())
        .is_allowed()
    {
        return Err(worth_authz::Error::QuorumUnmet {
            branch: actor.branch(),
            rule: unmet,
        }
        .into());
    }
    Ok(())
}
