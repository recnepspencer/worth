//! One action input bound to the committed subject. Approval reads, grant
//! reads, subject reads and the single-use nonce join the same writer fence.

use std::collections::BTreeSet;

use worth_authz::{
    ActionApprovalRequest, ApprovalDiscard, Audience, AuthorSet, BranchAuthorization,
    DisclosedField, RowRef,
};
use worth_id::{derive, BranchId, Derivation, Domain, EntityId, HomeId};
use worth_value::encode_column;

use crate::authors::CommitAuthors;

use crate::commit::{ActionQuorum, DbRoot, Tx};
use crate::constraints::{action_approval_key, action_nonce_key, approvals_at, Facts};

use crate::rows::{
    phase_stamp, presence_key, ApprovalRow, RowKey, RowSpace, Scope, AUTHORED, PRESENCE,
};
use crate::schema::{ActionSubject, ApprovalDecl};
use crate::view::ReadView;
use crate::Error;

/// Includes both parents, replay origins and replayed merge ranges.
const MAX_AUTHOR_WALK_COMMITS: usize = 1024;

/// A declared action's identity, canonical input and approval rule.
#[derive(Clone, Copy)]
pub struct ActionPlan {
    name: &'static str,
    subject: EntityId,
    input: [u8; 32],
    rule: ApprovalDecl,
}

/// This principal's vote at the root where it was recorded. A later
/// change of rights or authorship can change the tally.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApprovalOutcome {
    Counted,
    AlreadyCounted,
    Discarded(ApprovalDiscard),
}

/// Why a reader cannot establish readiness from the available evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessReason {
    SubjectUnavailable,
    AccountIdentitiesHidden,
    HistoryBoundExceeded,
    AuthorsUnknown,
}

/// The quorum as the requesting audience can observe it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActionReadiness {
    pub verdict: GateReadiness,
    pub reason: Option<ReadinessReason>,
    pub approvers: Vec<DisclosedField>,
    pub discarded: Vec<(DisclosedField, ApprovalDiscard)>,
}

impl ActionPlan {
    pub fn new(
        name: &'static str,
        version: u16,
        subject: EntityId,
        payload: &[u8],
        rule: ApprovalDecl,
    ) -> Self {
        let input = derive(
            Domain::ActionPlan,
            &[
                b"input",
                name.as_bytes(),
                &version.to_le_bytes(),
                &subject.to_le_bytes(),
                payload,
            ],
        );
        Self {
            name,
            subject,
            input,
            rule,
        }
    }

    /// Bind a keyed receipt to both the submitted payload and the expected
    /// plan. Replaying it never needs the subject's post-commit state.
    pub fn keyed_request(&self, request: [u8; 32], expected: [u8; 32]) -> [u8; 32] {
        derive(
            Domain::ActionPlan,
            &[b"receipt", &request, &self.input, &expected],
        )
    }

    fn key(&self, branch: BranchId) -> RowKey {
        action_approval_key(branch, self.name, self.subject)
    }

    fn digest(
        &self,
        home: HomeId,
        branch: BranchId,
        rows: &RowSpace,
        subject: &ActionSubject,
        cluster: u64,
    ) -> Result<[u8; 32], Error> {
        let entity = subject.row().entity();
        let presence = RowKey::new(Scope::Branch, cluster, entity, PRESENCE);
        let bundle = rows
            .bundle(&presence)?
            .ok_or(Error::UnknownEntity(entity))?;
        let mut hash = Derivation::new(Domain::ActionPlan)
            .framed(b"plan")
            .fixed(&home.to_bytes())
            .u64(branch.get())
            .fixed(&self.input);
        for (aspect, atom) in bundle.atoms() {
            // Bind the source fields once, independently of measured indexes.
            if !subject.includes(aspect) {
                continue;
            }
            let bytes = encode_column(&atom.cell().to_vec())?;
            hash = hash
                .fixed(&aspect.get().to_le_bytes())
                .framed(bytes.as_bytes());
        }
        Ok(hash.finish())
    }

    fn verify(
        &self,
        home: HomeId,
        branch: BranchId,
        rows: &RowSpace,
        (subject, cluster): (ActionSubject, u64),
        expected: [u8; 32],
    ) -> Result<RowRef, Error> {
        if self.digest(home, branch, rows, &subject, cluster)? != expected {
            return Err(Error::StalePlan);
        }
        Ok(subject.row())
    }

    /// Exhaustion and missing evidence both close author separation.
    /// Only the disclosed readiness view distinguishes their causes.
    fn authors(
        &self,
        root: &DbRoot,
        branch: BranchId,
    ) -> Result<(AuthorSet, Option<ReadinessReason>), Error> {
        match self.walk_authors(root, branch) {
            Err(Error::Merge(worth_merge::Error::WalkBudgetExhausted)) => Ok((
                AuthorSet::Unknown,
                Some(ReadinessReason::HistoryBoundExceeded),
            )),
            Ok(AuthorSet::Unknown) => {
                Ok((AuthorSet::Unknown, Some(ReadinessReason::AuthorsUnknown)))
            }
            result => Ok((result?, None)),
        }
    }

    fn walk_authors(&self, root: &DbRoot, branch: BranchId) -> Result<AuthorSet, Error> {
        if !self.rule.quorum().separates_authors() {
            return Ok(AuthorSet::known([]));
        }
        // Follow both parents only through the lifetime of this entity.
        // An unrelated commit never supplies an author.
        let mut pending = vec![root.reference(branch)?.head];
        let mut seen = BTreeSet::new();
        let mut authors = CommitAuthors::default();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            if seen.len() > MAX_AUTHOR_WALK_COMMITS {
                return Err(worth_merge::Error::WalkBudgetExhausted.into());
            }
            let node = root.commit(id)?;
            let rows = &node.snapshot.rows;
            let Some(placement) = rows.placement(self.subject)? else {
                continue;
            };
            let Some(bundle) = rows.bundle(&presence_key(placement, self.subject))? else {
                return Ok(AuthorSet::Unknown);
            };
            // Each commit clock exceeds both parents. The bundle stamp
            // covers removed aspects too, without loading the write log.
            if bundle.newest() >= phase_stamp(node.clock, AUTHORED) && !authors.record(&node) {
                return Ok(AuthorSet::Unknown);
            }
            pending.extend(&node.parents);
        }
        authors.finish(
            root,
            Some((self.subject, MAX_AUTHOR_WALK_COMMITS - seen.len())),
        )
    }
}

impl ReadView {
    /// Preview the complete stored subject on this one disclosed head.
    pub fn preview_action(&self, plan: &ActionPlan) -> Result<[u8; 32], Error> {
        let (subject, cluster) = self
            .action_subject(plan.subject)?
            .ok_or(Error::UnknownEntity(plan.subject))?;
        plan.digest(self.root.home, self.branch, self.rows(), &subject, cluster)
    }

    /// Suppress other principals before counting whenever the branch
    /// withholds account identities. Even an empty tally is then unknown.
    pub fn action_readiness_for(
        &self,
        plan: &ActionPlan,
        expected: [u8; 32],
    ) -> Result<ActionReadiness, Error> {
        let Some(subject) = self.action_subject(plan.subject)? else {
            return Ok(ActionReadiness {
                verdict: GateReadiness::Unknown,
                reason: Some(ReadinessReason::SubjectUnavailable),
                approvers: Vec::new(),
                discarded: Vec::new(),
            });
        };
        let row = plan.verify(self.root.home, self.branch, self.rows(), subject, expected)?;
        let reader = self.audience.principal();
        let visible = self
            .disclosed_principals(&[reader])?
            .first()
            .is_some_and(|field| field.value().is_some());
        let (mut current, mut stale) =
            approvals_at(&self.root.home_rows, plan.key(self.branch), expected)?;
        if !visible {
            current.retain(|id| *id == reader);
            stale.retain(|id| *id == reader);
        }
        let (authors, history) = plan.authors(&self.root, self.branch)?;
        let rules = [(plan.rule.id(), plan.rule.quorum())];
        let request = ActionApprovalRequest::new(self.audience, row, &current, &authors, &rules);
        let facts = Facts::new(&self.root.home_rows, self.rows());
        let auth = BranchAuthorization::all_from(self.schema.policy().clone());
        let progress = auth.quorum_progress(&facts, &request);
        facts.settle()?;
        let progress = progress?;
        let verdict = if !visible {
            GateReadiness::Unknown
        } else if progress.met
            && self
                .root
                .home_rows
                .get(&action_nonce_key(expected))?
                .is_none()
        {
            GateReadiness::Pass
        } else {
            GateReadiness::Fail
        };
        let stale = stale
            .into_iter()
            .map(|id| (id, ApprovalDiscard::PlanChanged));
        let discarded: Vec<_> = stale.chain(progress.discarded).collect();
        let reason = if !visible {
            Some(ReadinessReason::AccountIdentitiesHidden)
        } else if !progress.met {
            history
        } else {
            None
        };
        Ok(ActionReadiness {
            verdict,
            reason,
            approvers: self.disclosed_principals(&progress.counted)?,
            discarded: disclosed_discards(self, reader, &discarded)?,
        })
    }
}

impl Tx {
    /// Decide the exact plan against tracked, committed facts before
    /// running user writes. Any refusal rolls back the nonce with them.
    pub fn spend_action_approval(
        &mut self,
        plan: &ActionPlan,
        expected: [u8; 32],
    ) -> Result<(), Error> {
        let branch = self.branch;
        let subject = self.action_subject(plan.subject)?;
        let row = plan.verify(self.base.home, branch, self.rows.base(), subject, expected)?;
        self.spend_nonce(action_nonce_key(expected), Error::ActionPlanSpent)?;
        let (candidates, _) =
            self.with_facts(|facts| approvals_at(facts.home_rows(), plan.key(branch), expected))??;
        let quorum = ActionQuorum {
            row,
            rule: plan.rule,
            candidates,
            authors: plan.authors(&self.base, branch)?.0,
        };
        self.decide_action_quorum(&quorum)?;
        self.governed.action = Some(Box::new(quorum));
        Ok(())
    }
}

/// One gate's verdict over what a merge would land.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GateReadiness {
    Pass,
    Fail,
    /// The requester does not read all the gate decides, or the merge
    /// cannot land yet (a conflict or a law blocks it).
    Unknown,
}

/// The discarded approvals `view`'s reader may be told of: each approver
/// it may see, and its own. Why an approver it may not see was discarded
/// (an older plan, a deactivation, a missing right, an authorship) would
/// tell it about that approver, so such an approval is left out whole.
pub fn disclosed_discards(
    view: &ReadView,
    reader: EntityId,
    discards: &[(EntityId, ApprovalDiscard)],
) -> Result<Vec<(DisclosedField, ApprovalDiscard)>, Error> {
    let who: Vec<_> = discards.iter().map(|(who, _)| *who).collect();
    let shown = view.disclosed_principals(&who)?;
    let paired = shown.into_iter().zip(discards);
    let told = paired
        .filter(|(shown, (who, _))| *who == reader || matches!(shown, DisclosedField::Value(_)));
    Ok(told.map(|(shown, (_, why))| (shown, *why)).collect())
}

impl ActionPlan {
    /// Decide one vote against the root being published.
    pub fn vote(
        &self,
        root: &DbRoot,
        schema: &crate::Schema,
        actor: Audience,
        expected: [u8; 32],
    ) -> Result<(RowKey, ApprovalOutcome), Error> {
        let branch = actor.branch();
        let approver = actor.principal();
        let auth = BranchAuthorization::all_from(schema.policy().clone());
        let rows = &root.head(branch)?.snapshot.rows;
        let placement = rows
            .placement(self.subject)?
            .ok_or(Error::UnknownEntity(self.subject))?;
        let row = RowRef::new(self.subject, placement.scope);
        let facts = Facts::new(&root.home_rows, rows);
        let rule = (self.rule.id(), self.rule.quorum());
        let eligible = schema
            .require_action_subject(&facts, actor, row)
            .and_then(|subject| {
                auth.authorize_action_approval(&facts, actor, subject.row(), rule)?;
                Ok((subject, placement.cluster))
            });
        facts.settle()?;
        let row = self.verify(root.home, branch, rows, eligible?, expected)?;
        if root.home_rows.get(&action_nonce_key(expected))?.is_some() {
            return Err(Error::ActionPlanSpent);
        }
        // Only this vote can influence the receipt, even when the
        // principal cannot read any other account.
        let key = self.key(branch).with_item(approver);
        let (authors, _) = self.authors(root, branch)?;
        let votes = [approver];
        let rules = [rule];
        let request = ActionApprovalRequest::new(actor, row, &votes, &authors, &rules);
        let progress = auth.quorum_progress(&facts, &request);
        facts.settle()?;
        let outcome = if let Some((_, why)) = progress?.discarded.first() {
            ApprovalOutcome::Discarded(*why)
        } else if let Some(old) = root.home_rows.get(&key)?
            && ApprovalRow::decode(old.cell())?.digest == expected
        {
            ApprovalOutcome::AlreadyCounted
        } else {
            ApprovalOutcome::Counted
        };
        Ok((key, outcome))
    }
}
