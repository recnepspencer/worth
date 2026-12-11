//! One action input bound to the committed subject. Approval reads, grant
//! reads, subject reads and the single-use nonce join the same writer fence.

use std::collections::BTreeSet;

use worth_authz::{
    ActionApprovalRequest, ApprovalDiscard, Audience, AuthorSet, BranchAuthorization,
    DisclosedField, RowRef,
};
use worth_id::{derive, BranchId, Derivation, Domain, EntityId, HomeId};
use worth_value::encode_column;

use super::approval::recorded;
use super::merge_policy::CommitAuthors;
use super::readiness::disclosed_discards;
use super::{GateReadiness, Home, Receipt};
use crate::commit::{ActionQuorum, DbRoot, Tx};
use crate::constraints::{action_approval_key, action_nonce_key, approvals_at, Facts};
use crate::lifecycle::{admit, RecordApprovalOp};
use crate::rows::{
    directory_key, phase_stamp, presence_key, DirectoryRow, RowKey, RowSpace, Scope, AUTHORED,
    PRESENCE,
};
use crate::schema::ApprovalDecl;
use crate::view::{DisclosedLookup, ReadView};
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

/// The quorum as the requesting audience can observe it.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActionReadiness {
    pub verdict: GateReadiness,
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
        cluster: u64,
    ) -> Result<[u8; 32], Error> {
        let presence = RowKey::new(Scope::Branch, cluster, self.subject, PRESENCE);
        let bundle = rows
            .bundle(&presence)?
            .ok_or(Error::UnknownEntity(self.subject))?;
        let mut hash = Derivation::new(Domain::ActionPlan)
            .framed(b"plan")
            .fixed(&home.to_bytes())
            .u64(branch.get())
            .fixed(&self.input);
        for (aspect, atom) in bundle.atoms() {
            let bytes = encode_column(&atom.cell().to_vec())?;
            hash = hash
                .fixed(&aspect.get().to_le_bytes())
                .framed(bytes.as_bytes());
        }
        Ok(hash.finish())
    }

    fn authors(&self, root: &DbRoot, branch: BranchId) -> Result<AuthorSet, Error> {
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
                return Ok(AuthorSet::Unknown);
            }
            let node = root.commit(id)?;
            let rows = &node.snapshot.rows;
            let Some(directory) = rows.get(&directory_key(self.subject))? else {
                continue;
            };
            let placement = DirectoryRow::decode(directory.cell())?;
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
    /// A full-state digest could disclose changes to a withheld field.
    /// Check the declared shape so optional field presence stays private too.
    fn action_subject(&self, plan: &ActionPlan) -> Result<Option<(RowRef, u64)>, Error> {
        self.disclose(|disclosure| {
            let DisclosedLookup::Visible(at) = self.locate_in(plan.subject, disclosure)? else {
                return Ok(None);
            };
            Ok(self
                .schema
                .observes_subject(disclosure, at.row())?
                .then_some((at.row(), at.cluster())))
        })
    }

    /// Preview the complete stored subject on this one disclosed head.
    pub fn preview_action(&self, plan: &ActionPlan) -> Result<[u8; 32], Error> {
        let (_, cluster) = self
            .action_subject(plan)?
            .ok_or(Error::UnknownEntity(plan.subject))?;
        plan.digest(self.root.home, self.branch, self.rows(), cluster)
    }

    /// Suppress other principals before counting whenever the branch
    /// withholds account identities. Even an empty tally is then unknown.
    pub fn action_readiness_for(
        &self,
        plan: &ActionPlan,
        expected: [u8; 32],
    ) -> Result<ActionReadiness, Error> {
        let Some((row, cluster)) = self.action_subject(plan)? else {
            return Ok(ActionReadiness {
                verdict: GateReadiness::Unknown,
                approvers: Vec::new(),
                discarded: Vec::new(),
            });
        };
        if plan.digest(self.root.home, self.branch, self.rows(), cluster)? != expected {
            return Err(Error::StalePlan);
        }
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
        let authors = plan.authors(&self.root, self.branch)?;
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
        Ok(ActionReadiness {
            verdict,
            approvers: self.disclosed_principals(&progress.counted)?,
            discarded: disclosed_discards(self, reader, &discarded)?,
        })
    }
}

impl Home {
    /// Record one eligible principal's approval on the current root.
    /// Author separation applies when counting, including in readiness.
    pub fn record_action_approval(
        &self,
        branch: BranchId,
        approver: EntityId,
        plan: &ActionPlan,
        expected: [u8; 32],
    ) -> Result<Receipt, Error> {
        let pass = admit::<RecordApprovalOp>(&self.shared.admission)?;
        let auth = BranchAuthorization::all_from(self.shared.schema.policy().clone());
        self.moved(&pass, &[], |root| {
            let at = self.now()?;
            let actor = Audience::new(approver, branch, at);
            let rows = &root.head(branch)?.snapshot.rows;
            let placement = rows
                .get(&directory_key(plan.subject))?
                .ok_or(Error::UnknownEntity(plan.subject))?;
            let placement = DirectoryRow::decode(placement.cell())?;
            let row = RowRef::new(plan.subject, placement.scope);
            let facts = Facts::new(&root.home_rows, rows);
            let rule = (plan.rule.id(), plan.rule.quorum());
            let eligible = self
                .shared
                .schema
                .require_action_subject(&facts, actor, row)
                .and_then(|()| {
                    auth.authorize_action_approval(&facts, actor, row, rule)
                        .map_err(Error::from)
                });
            facts.settle()?;
            eligible?;
            if plan.digest(root.home, branch, rows, placement.cluster)? != expected {
                return Err(Error::StalePlan);
            }
            if root.home_rows.get(&action_nonce_key(expected))?.is_some() {
                return Err(Error::ActionPlanSpent);
            }
            Ok(recorded(plan.key(branch).with_item(approver), expected, at))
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
        let directory = self
            .rows
            .get_committed(&directory_key(plan.subject))?
            .ok_or(Error::UnknownEntity(plan.subject))?;
        let placement = DirectoryRow::decode(&directory)?;
        let row = RowRef::new(plan.subject, placement.scope);
        self.require_action_subject(row)?;
        let cluster = placement.cluster;
        self.rows
            .note_range_read(&RowKey::entity_range(Scope::Branch, cluster, plan.subject))?;
        if plan.digest(self.base.home, branch, self.rows.base(), cluster)? != expected {
            return Err(Error::StalePlan);
        }
        self.spend_nonce(action_nonce_key(expected), Error::ActionPlanSpent)?;
        let (candidates, _) =
            self.with_facts(|facts| approvals_at(facts.home_rows(), plan.key(branch), expected))??;
        let quorum = ActionQuorum {
            row,
            rule: plan.rule,
            candidates,
            authors: plan.authors(&self.base, branch)?,
        };
        self.decide_action_quorum(&quorum)?;
        self.governed.action = Some(Box::new(quorum));
        Ok(())
    }
}
