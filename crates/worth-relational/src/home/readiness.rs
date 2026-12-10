//! How ready a merge is to land under its target's policy, as one
//! requester may know it: each gate's verdict over what the merge would
//! land, and each triggered approval rule's progress. A gate is reported
//! passing or failing only when the requester reads the whole scope it
//! decides — one row it sees, or a partition every row of which it reads
//! — over fields disclosed whenever their rows are; otherwise it is
//! unknown, so a verdict never discloses what the requester may not read
//! (S8). Readiness writes nothing and works on one root.

use std::collections::BTreeSet;

use worth_authz::{
    Ability, Audience, BranchAuthorization, FieldPolicy, GateId, MergeRequest, PartitionAccess,
    Rights, RuleId,
};
use worth_id::{BranchId, EntityId};

use super::merge_gate::touched_rows;
use super::merge_policy::{authors_of, triggered};
use super::merge_preview::Merge;
use super::merging::merge_inputs;
use super::Home;
use crate::constraints::{approvers_of, gate_scope, Facts};
use crate::git::Resolutions;
use crate::lifecycle::{admit, PreviewMergeOp};
use crate::rows::Draft;
use crate::schema::{GateDecl, GateLanding, InvariantScope, RefMove};
use crate::view::{ReadView, Reader};
use crate::Error;

/// One gate's verdict over what a merge would land.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GateReadiness {
    Pass,
    Fail,
    /// The requester does not read all the gate decides, or the merge
    /// cannot land yet (a conflict or a law blocks it).
    Unknown,
}

/// One triggered approval rule's progress.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovalProgress {
    /// Whether the recorded approvals of the plan meet the rule's quorum
    /// now, for this requester as the merging actor.
    pub met: bool,
    /// Every principal who recorded an approval of exactly this plan.
    pub approvers: Vec<EntityId>,
}

/// A merge's readiness under its target's policy.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MergeReadiness {
    pub gates: Vec<(GateId, GateReadiness)>,
    pub approvals: Vec<(RuleId, ApprovalProgress)>,
}

impl Home {
    /// How ready merging `source` into `target` by the plan `resolutions`
    /// make is for `requester` to land now. A target under no policy is
    /// ready with nothing to report.
    pub fn merge_readiness(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
        requester: impl Into<Reader>,
    ) -> Result<MergeReadiness, Error> {
        self.readiness_of((target, source), resolutions, requester.into())
    }

    fn readiness_of(
        &self,
        (target, source): (BranchId, BranchId),
        resolutions: &Resolutions,
        reader: Reader,
    ) -> Result<MergeReadiness, Error> {
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let (into, from, bases, digest) = self.plan(&root, target, source, resolutions)?;
        let inputs = merge_inputs(&root, (into, from), &bases)?;
        let head = &root.head(target)?.snapshot.rows;
        let facts = Facts::new(&root.home_rows, head);
        let protection = facts.protection(target, root.reference(target)?.sharing.protection());
        facts.settle()?;
        let schema = &self.shared.schema;
        let Some(policy) = schema.branch_policy(protection.policy())? else {
            return Ok(MergeReadiness::default());
        };
        let now = self.now()?;
        let view = ReadView::at(schema.clone(), root.clone(), reader.on(target, now), None)?;
        let (movement, mut landed) = if bases.contains(&from) {
            (RefMove::Merge, Some(Draft::new(head.clone())))
        } else if bases.contains(&into) && !self.lands_by_commit(&root, target, &inputs)? {
            (
                RefMove::FastForward,
                Some(Draft::new(inputs.source.clone())),
            )
        } else {
            let merge = Merge {
                pass: &pass,
                root: &root,
                target,
                inputs: &inputs,
                source: &inputs.source,
            };
            let merged = self.merged_on(&merge, resolutions)?.ok();
            (RefMove::Merge, merged.map(|tx| tx.rows))
        };
        let landing = GateLanding {
            target,
            movement,
            source_head: Some(from),
            bases: bases.clone(),
        };
        let mut gates = Vec::with_capacity(policy.gates().len());
        for gate in policy.gates() {
            let verdict = match &mut landed {
                None => GateReadiness::Unknown,
                Some(draft) => self.gate_readiness(gate, &landing, draft, &view)?,
            };
            gates.push((gate.id(), verdict));
        }
        let sides = [head, &inputs.source];
        let touched = touched_rows(&inputs.source_keys, sides)?;
        let rules = triggered(policy, &inputs.source_keys, &touched, sides)?;
        let approvers = approvers_of(&root.home_rows, (target, source), digest)?;
        let authors = authors_of(&root, from, &bases)?;
        let audience = Audience::new(reader.principal(), target, now);
        let authorization = BranchAuthorization::all_from(schema.policy().clone());
        let facts = Facts::new(&root.home_rows, head);
        let mut approvals = Vec::with_capacity(rules.len());
        for rule in rules {
            let demanded = [(rule.id(), rule.quorum())];
            let request = MergeRequest::new(audience, source, &touched)
                .approved_by_all(&approvers)
                .authored_by(&authors)
                .quorum(&demanded);
            let met = match authorization.quorum_progress(&facts, &request) {
                Ok(_) => true,
                Err(
                    worth_authz::Error::QuorumUnmet { .. }
                    | worth_authz::Error::AuthorsUnknown { .. },
                ) => false,
                Err(error) => return Err(error.into()),
            };
            let approvers = approvers.clone();
            approvals.push((rule.id(), ApprovalProgress { met, approvers }));
        }
        facts.settle()?;
        Ok(MergeReadiness { gates, approvals })
    }

    /// `gate`'s verdict over `draft`, known only when `view`'s audience
    /// reads all it decides.
    fn gate_readiness(
        &self,
        gate: &GateDecl,
        landing: &GateLanding,
        draft: &mut Draft,
        view: &ReadView,
    ) -> Result<GateReadiness, Error> {
        // A gate refusing to choose a scope decides on the movement alone,
        // which the requester knows.
        let Some((scope, rows)) = gate_scope(gate, landing, draft)? else {
            return Ok(GateReadiness::Fail);
        };
        if !self.reads_whole(gate, scope, view)? {
            return Ok(GateReadiness::Unknown);
        }
        Ok(match (gate.check)(landing, scope, &rows) {
            Ok(()) => GateReadiness::Pass,
            Err(_) => GateReadiness::Fail,
        })
    }

    /// Whether `view`'s audience reads every value `gate` decides over
    /// `scope`: only fields disclosed whenever their rows are, of one row
    /// it sees or of a partition it reads whole.
    fn reads_whole(
        &self,
        gate: &GateDecl,
        scope: InvariantScope,
        view: &ReadView,
    ) -> Result<bool, Error> {
        let schema = &self.shared.schema;
        let mut open = BTreeSet::new();
        for aspect in &gate.reads {
            let decl = schema.aspect(*aspect)?;
            let width = u32::try_from(decl.width()).unwrap_or(u32::MAX);
            open.insert((0..width).all(|i| decl.field_policy(i) == Some(FieldPolicy::Open)));
        }
        if open.contains(&false) {
            return Ok(false);
        }
        match scope {
            InvariantScope::Row(entity) => view.exists(entity),
            InvariantScope::Partition(partition) => view.disclose(|disclosure| {
                let needs = Rights::NONE.with(Ability::Read);
                Ok(disclosure.partition_access(partition, needs) == PartitionAccess::Whole)
            }),
            InvariantScope::ChildrenOf(_) | InvariantScope::Table => Ok(false),
        }
    }
}
