//! How ready a merge is to land under its target's policy, as one
//! requester may know it: each gate's verdict over what the merge would
//! land, and each triggered approval rule's progress. A gate is reported
//! passing or failing only when the requester reads the whole scope it
//! decides — one row it sees, or a partition every row of which it reads
//! — over fields disclosed whenever their rows are; otherwise it is
//! unknown, so a verdict never discloses what the requester may not read
//! (S8). Only the source changes the requester reads decide which rules
//! a merge triggers and how far their quorums are met, and approvers are
//! disclosed as an account's actor is, each one a rule does not count with
//! why. Readiness is worked out for a lander, the requester or a principal
//! whose identity the requester's accounts disclose, so asking it of
//! another lander tells nothing an account withholds. It writes nothing, and is
//! worked out on the one root and the one merged draft its preview was —
//! every conflict the requester may not see kept on the target — so a
//! hidden row never moves a verdict it is shown.

use std::collections::BTreeSet;

use worth_authz::{
    Ability, ApprovalDiscard, Audience, BranchAuthorization, DisclosedField, Disclosure,
    FieldPolicy, GateId, GrantTarget, MergeRequest, PartitionAccess, Rights, RuleId,
};
use worth_id::{BranchId, EntityId};

use super::blind::{readable, readable_over};
use super::merge_policy::{authors_of, triggered};
use super::merge_preview::{MergeLanding, Reviewed};
use super::Home;
use crate::commit::DbRoot;
use crate::constraints::{approvals_of, gate_scope, Facts, Moved};
use crate::git::Resolutions;
use crate::lifecycle::{admit, PreviewMergeOp};
use crate::rows::{Draft, RowSpace};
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
    /// now, for this requester as the merging actor, over what it reads.
    pub met: bool,
    /// Every recorded approver of exactly this plan the rule counts,
    /// disclosed as an account's actor is (a sensitive field).
    pub approvers: Vec<DisclosedField>,
    /// Every other recorded approver of this merge, of this plan or an
    /// earlier one, with why the rule does not count it: only the
    /// requester's own approval and those of approvers it may see (with
    /// `ReadSensitive`), so a discard tells nothing of anyone it may not.
    pub discarded: Vec<(DisclosedField, ApprovalDiscard)>,
}

/// A merge's readiness under its target's policy.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MergeReadiness {
    pub gates: Vec<(GateId, GateReadiness)>,
    pub approvals: Vec<(RuleId, ApprovalProgress)>,
}

impl Home {
    /// What merging `source` into `target` by the plan `resolutions` would
    /// land as `reader` observes it, and how ready it is for `lander` to
    /// land now as `reader` may know it, worked out together on one root.
    /// A target under no policy is ready with nothing to report. A lander
    /// other than the reader is refused unless the reader's accounts on
    /// the target disclose its identity.
    pub fn review_merge(
        &self,
        (target, source): (BranchId, BranchId),
        resolutions: &Resolutions,
        (reader, lander): (Reader, EntityId),
    ) -> Result<(MergeLanding, MergeReadiness), Error> {
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let mut reviewed =
            self.reviewed(&pass, &root, (target, source), resolutions, Some(reader))?;
        let readiness =
            self.readiness_of(&root, (target, source), &mut reviewed, (reader, lander))?;
        Ok((reviewed.landing, readiness))
    }

    fn readiness_of(
        &self,
        root: &DbRoot,
        (target, source): (BranchId, BranchId),
        reviewed: &mut Reviewed,
        (reader, lander): (Reader, EntityId),
    ) -> Result<MergeReadiness, Error> {
        let head = &root.head(target)?.snapshot.rows;
        let facts = Facts::new(&root.home_rows, head);
        let protection = facts.protection(target, root.reference(target)?.sharing.protection());
        facts.settle()?;
        let schema = &self.shared.schema;
        let Some(policy) = schema.branch_policy(protection.policy())? else {
            return Ok(MergeReadiness::default());
        };
        let Some((view, from_view)) = reviewed.views.as_ref() else {
            return Ok(MergeReadiness::default());
        };
        let shown = view.disclosed_principals(&[lander])?;
        if lander != reader.principal() && !matches!(&shown[..], [DisclosedField::Value(_)]) {
            return Err(worth_authz::Error::MissingRight {
                principal: reader.principal(),
                ability: Ability::ReadSensitive,
                target: GrantTarget::Branch(target),
            }
            .into());
        }
        let (from, bases, digest) = reviewed.plan.clone();
        let movement = reviewed
            .draft
            .as_ref()
            .map_or(RefMove::Merge, |(movement, _)| *movement);
        let landing = GateLanding {
            target,
            movement,
            actor: Some(lander),
            source_head: Some(from),
            bases: bases.clone(),
        };
        let moved = match &reviewed.draft {
            Some((_, draft)) => Some(Moved::between(head, &landed(draft)?)?),
            None => None,
        };
        let mut gates = Vec::with_capacity(policy.gates().len());
        for gate in policy.gates() {
            let verdict = match (&mut reviewed.draft, &moved) {
                (Some((_, draft)), Some(moved)) => {
                    let sides = (view, from_view, &reviewed.inputs.source);
                    self.gate_readiness(gate, &landing, (draft, moved), sides)?
                }
                (None, _) | (_, None) => GateReadiness::Unknown,
            };
            gates.push((gate.id(), verdict));
        }
        let sides = [head, &reviewed.inputs.source];
        let visible = &mut reviewed.visible;
        let landing = reviewed.draft.as_ref().map(|(_, draft)| draft);
        let mut touched = reviewed.inputs.touched(schema, visible, head, landing)?;
        let mut candidate = None;
        if self.shared.graphs.get().is_some()
            && let Some(draft) = landing
            && let Some(proposed) = &reviewed.landing.candidate
        {
            let after = proposed.view();
            let keys = draft.written().into_iter().collect();
            let shown =
                self.visible_keys(&(view.clone(), after.clone()), (head, after.rows()), &keys)?;
            touched.extend(super::merge_gate::touched_rows(
                &shown,
                [head, after.rows()],
            )?);
            touched.sort();
            touched.dedup();
            visible.extend(shown);
            candidate = Some(after.rows());
        }
        let rules = triggered(policy, visible, &touched, sides, candidate)?;
        let (approvers, stale) = approvals_of(&root.home_rows, (target, source), digest)?;
        let authors = authors_of(root, from, &bases)?;
        let audience = Audience::new(lander, target, self.now()?);
        let authorization = BranchAuthorization::all_from(schema.policy().clone());
        let facts = Facts::new(&root.home_rows, head);
        let at_source = facts.with_branch(&reviewed.inputs.source);
        let mut approvals = Vec::with_capacity(rules.len());
        for rule in rules {
            let demanded = [(rule.id(), rule.quorum())];
            let request = MergeRequest::new(audience, source, &touched)
                .source_facts(&at_source)
                .approved_by_all(&approvers)
                .authored_by(&authors)
                .quorum(&demanded);
            let progress = authorization.quorum_progress(&facts, &request)?;
            let stale = stale.iter().map(|who| (*who, ApprovalDiscard::PlanChanged));
            let discards: Vec<_> = stale.chain(progress.discarded).collect();
            let discarded = disclosed_discards(view, reader.principal(), &discards)?;
            approvals.push((
                rule.id(),
                ApprovalProgress {
                    met: progress.met,
                    approvers: view.disclosed_principals(&progress.counted)?,
                    discarded,
                },
            ));
        }
        at_source.settle()?;
        facts.settle()?;
        Ok(MergeReadiness { gates, approvals })
    }

    /// `gate`'s verdict over `draft`, known only when `view`'s audience
    /// reads all it decides.
    fn gate_readiness(
        &self,
        gate: &GateDecl,
        landing: &GateLanding,
        (draft, moved): (&mut Draft, &Moved),
        sides: (&ReadView, &ReadView, &RowSpace),
    ) -> Result<GateReadiness, Error> {
        // A gate refusing to choose a scope decides on the movement alone,
        // which the requester knows.
        let Some((scope, rows)) = gate_scope(gate, landing, (draft, moved))? else {
            return Ok(GateReadiness::Fail);
        };
        if !self.reads_whole(gate, scope, sides, draft)? {
            return Ok(GateReadiness::Unknown);
        }
        Ok(match gate.check(landing, scope, &rows) {
            Ok(()) => GateReadiness::Pass,
            Err(_) => GateReadiness::Fail,
        })
    }

    /// Whether `view`'s audience reads every value `gate` decides over
    /// `scope`: only fields disclosed whenever their rows are, of one row
    /// it sees both on the head and where the merge would leave it, or of
    /// a partition it reads whole. A row is seen only where the target
    /// head, the source and the merged rows each let the audience see it,
    /// relations each of them holds included; a partition is read whole
    /// only when it is on each of the three.
    fn reads_whole(
        &self,
        gate: &GateDecl,
        scope: InvariantScope,
        (view, from, source): (&ReadView, &ReadView, &RowSpace),
        draft: &Draft,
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
        let merged = landed(draft)?;
        match scope {
            InvariantScope::Row(entity) => Ok(view.exists(entity)?
                && readable(from, source, entity)?
                && readable_over(view, &merged, entity)?),
            InvariantScope::Partition(partition) => {
                let whole = |disclosure: &Disclosure<'_>| {
                    let needs = Rights::NONE.with(Ability::Read);
                    Ok(disclosure.partition_access(partition, needs) == PartitionAccess::Whole)
                };
                Ok(view.disclose(whole)?
                    && from.disclose(whole)?
                    && view.disclose_over(&merged, whole)?)
            }
            // Which rows a merge changes may itself be hidden.
            InvariantScope::ChildrenOf(_) | InvariantScope::Table | InvariantScope::Changed => {
                Ok(false)
            }
        }
    }
}

/// The rows `draft` would land: its base with its changes applied.
fn landed(draft: &Draft) -> Result<RowSpace, Error> {
    let mut merged = draft.base().clone();
    merged.apply_phased(&draft.changes()?, 0)?;
    Ok(merged)
}

/// The discarded approvals `view`'s reader may be told of: each approver
/// it may see, and its own. Why an approver it may not see was discarded
/// (an older plan, a deactivation, a missing right, an authorship) would
/// tell it about that approver, so such an approval is left out whole.
pub(super) fn disclosed_discards(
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
