//! A commit checks its target's gates on the tracked draft. Only the
//! mover's authority can waive a refusal. The commit records every waiver,
//! the approvers a merge counted and the origin of a replay.

use super::tx::Tx;
use crate::{
    constraints::{enforce_gates, refused_gates, Moved},
    git::{Attribution, CommitMeta, Transfer},
    lifecycle::Transition,
    rows::{LoggedWrite, RowKey, RowSpace},
    schema::{ApprovalDecl, GateLanding, RefMove},
    Error,
};
use std::collections::{BTreeMap, BTreeSet};
use worth_authz::{
    Ability, AbilityId, ActionApprovalRequest, Audience, AuthorSet, Authorizer,
    BranchAuthorization, Bypass, FactReader, GateId, PublicationEdits, QuorumExpr, RebacPolicy,
    RowRef, RuleId,
};
use worth_id::{CommitId, EntityId};

/// The immutable evidence from the action's tracked snapshot. The
/// principal grants that count are decided again at the seal instant.
#[derive(Clone, Debug)]
pub(crate) struct ActionQuorum {
    pub(crate) row: RowRef,
    pub(crate) rule: ApprovalDecl,
    pub(crate) candidates: Vec<EntityId>,
    pub(crate) authors: AuthorSet,
    pub(crate) case: CaseSeal,
}

#[derive(Clone, Debug)]
pub(crate) struct CaseSeal {
    pub(crate) equal: bool,
    pub(crate) answers: Vec<crate::StandingVerdict>,
    pub(crate) deadline: Option<worth_value::Timestamp>,
}

/// On whose right an asked row receives its value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupplyRight {
    /// The asker, who held Write on the subject, named this agent when it
    /// dispatched the question. The agent needs only to read what was read.
    Asked,
    /// The writer's own Write on the subject.
    Own,
}

/// A row this attempt supplies: an asked row, or a part of one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Supplied {
    /// The asked row whose value the attempt supplies.
    pub(super) answer: EntityId,
    pub(super) right: SupplyRight,
}

/// The governance a commit carries beyond its rows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Governed {
    required: BTreeSet<(GateId, EntityId)>,
    pub(super) subject: Option<EntityId>,
    /// Retain each witnessed writer after its subaction returns.
    pub(super) writers: BTreeMap<EntityId, EntityId>,
    /// The asked rows this attempt supplies a value for, with their parts.
    pub(super) supplies: BTreeMap<EntityId, Supplied>,
    pub(super) reviewing: bool,
    pub(crate) signed: Option<worth_authz::SignedAction>,
    /// For a merge: the source head, every base it lands from and the
    /// refs published in its frame.
    pub(crate) landing: Option<(CommitId, Vec<CommitId>, PublicationEdits)>,
    /// The commit a pick or revert replays.
    pub(crate) replayed_from: Option<CommitId>,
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
    /// The principal this commit is made for: its bound actor, else the mover a merge names,
    /// else the principal a program transition was authorized for.
    fn principal(&self) -> Option<Audience> {
        self.authority.account_principal()
    }
    /// Home fences a refusal against the same root and principal used at seal.
    pub fn gate_audience(&self) -> Option<Audience> {
        self.principal().filter(|_| self.schema.has_gates())
    }
    /// The movement the target's gates decide, made by the commit's principal.
    fn landing(&self, now: worth_value::Timestamp) -> GateLanding {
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
            now,
            movement,
            actor: self.principal().map(|audience| audience.principal()),
            source_head,
            bases,
            edits: edits.admitted(self.governed.signed.clone()),
        }
    }
    /// Track even an empty opening predicate. Recheck the settled destination
    /// too, so a release action cannot break its own prerequisite.
    pub fn require_unbroken(&mut self, gate: GateId, owner: EntityId) -> Result<(), Error> {
        let fields = self.schema.references(gate)?;
        let hits = self.indexes.broken(
            &self.schema,
            fields,
            Some(owner),
            Some((&self.indexes, self.probes.get_mut())),
        )?;
        require_clean_scope(self.branch, gate, &hits, |id, field| {
            let shown = self
                .field_reader()?
                .disclosed_aspects(id, &[field.source, field.standing])?;
            Ok(shown.is_some_and(|slots| slots.iter().all(|v| *v)))
        })?;
        self.governed.required.insert((gate, owner));
        Ok(())
    }

    /// Read protection and bypass rights through the tracked drafts.
    pub(super) fn check_policy(
        &mut self,
        snapshot: &crate::git::Snapshot,
        work: &worth_exec::Work,
        disclose: Option<&crate::constraints::GateDisclosure<'_>>,
        source: Option<worth_id::BranchId>,
        now: &dyn Fn() -> Result<worth_value::Timestamp, Error>,
    ) -> Result<(), Error> {
        let (branch, sharing) = (self.branch, self.reference.sharing);
        let protection = self.with_facts(|facts| facts.protection(branch, sharing.protection()))?;
        let schema = self.schema.clone();
        for &(gate, owner) in &self.governed.required {
            let fields = schema.references(gate)?;
            let hits = snapshot
                .indexes
                .broken(&schema, fields, Some(owner), None)?;
            require_clean_scope(branch, gate, &hits, |id, field| match disclose {
                Some(shown) => {
                    crate::constraints::visible_pick(&schema, &snapshot.rows, shown, id, field)
                }
                None => Ok(false),
            })?;
        }
        let Some(policy) = schema.branch_policy(protection.policy())? else {
            return Ok(());
        };
        if policy.gates().is_empty() {
            return Ok(());
        }
        let landing = self.landing(now()?);
        let indexes = crate::constraints::RuleIndexes {
            schema: &schema,
            candidate: &snapshot.indexes,
            work,
            fence: Some((&self.indexes, self.probes.get_mut())),
        };
        let moved = if policy
            .gates()
            .iter()
            .any(|gate| matches!(gate, crate::PolicyGate::Rows(_)))
        {
            Moved::of_draft(&self.rows)?
        } else {
            Moved::unchanged(self.rows.base())
        };
        let refused = refused_gates(
            policy,
            &landing,
            (&mut self.rows, &moved),
            indexes,
            (disclose, &snapshot.rows),
        )?;
        let bypassed = enforce_gates(branch, refused, |_, bypass| match bypass {
            Bypass::By(ability) => self.may_bypass(Ability::Custom(ability)),
            Bypass::Never => Ok(false),
        })?;
        self.governed.bypassed.extend_from_slice(&bypassed);
        self.observations.validity.gates = Some(Box::new(super::GateFence {
            landing,
            purpose: self.gate_audience().and_then(|a| a.purpose()),
            source,
            bypassed,
        }));
        Ok(())
    }
    /// Whether the commit's principal holds `ability` on its branch now, from facts read through
    /// the tracked drafts: a grant or a break-glass elevation revoked or lapsed meanwhile
    /// refuses the bypass at the fence.
    fn may_bypass(&mut self, ability: Ability) -> Result<bool, Error> {
        let Some(principal) = self.principal() else {
            return Ok(false);
        };
        let (policy, branch) = (self.schema.policy().clone(), self.branch);
        self.with_facts(|facts| {
            let access = Authorizer::new(facts, &policy).access(principal)?.acting();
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
            meta.signed = governed.signed;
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
        let case = &quorum.case;
        // Authz has already allocated distinct, eligible signers for
        // compound clauses. A waived rule requires no signatures.
        let needed = match quorum.rule.quorum() {
            QuorumExpr::AtLeast { count, .. } | QuorumExpr::Group { count, .. }
                if bypassed.is_empty() =>
            {
                usize::from(count.get())
            }
            QuorumExpr::AtLeast { .. }
            | QuorumExpr::Group { .. }
            | QuorumExpr::Any(_)
            | QuorumExpr::All(_)
            | QuorumExpr::AllDistinct(_)
            | QuorumExpr::BranchGroups { .. } => 0,
        };
        if !crate::kernel::admit_case(
            case.equal,
            approvers.len(),
            needed,
            &case.answers,
            actor.at().unix_micros(),
            case.deadline.map(|d| d.unix_micros()),
        ) {
            return Err(Error::StalePlan(
                if case.deadline.is_some_and(|end| actor.at() >= end) {
                    crate::StalePlanReason::Expired
                } else {
                    crate::StalePlanReason::EvidenceChanged
                },
            ));
        }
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
    let ability = Ability::Custom(ability);
    let access = Authorizer::new(facts, policy).access(actor)?.acting();
    if !access.check_branch(ability, actor.branch()).is_allowed() {
        return Err(worth_authz::Error::QuorumUnmet {
            branch: actor.branch(),
            rule: unmet,
        }
        .into());
    }
    Ok(())
}

/// A private row earlier in the index must not mask a public refusal.
fn require_clean_scope(
    branch: worth_id::BranchId,
    gate: GateId,
    hits: &[(EntityId, crate::StandingField)],
    mut visible: impl FnMut(EntityId, &crate::StandingField) -> Result<bool, Error>,
) -> Result<(), Error> {
    if hits.is_empty() {
        return Ok(());
    }
    for &(id, field) in hits {
        if visible(id, &field)? {
            return Err(Error::GateRefused {
                gate,
                reason: Some("broken_reference"),
                subject: Some(id),
            });
        }
    }
    Err(crate::constraints::unreadable(branch))
}
