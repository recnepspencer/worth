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
    Ability, Audience, BranchAuthorization, DisclosedField, Disclosure, FieldPolicy, GateId,
    GrantTarget, MergeRequest, PartitionAccess, Rights, RuleId,
};
use worth_id::{BranchId, EntityId};

use super::blind::{readable, readable_over};
use super::merge_policy::triggered;
use super::merge_preview::{MergeLanding, Reviewed};
use super::Home;
use crate::{Error, ReleaseFence};
use worth_relational::DbRoot;
use worth_relational::Resolutions;
use worth_relational::{admit, PreviewMergeOp};
use worth_relational::{approval_key, gate_scope, Facts, Moved};
use worth_relational::{authors_of, ApprovalProgress, GateReadiness};
use worth_relational::{Draft, RowSpace};
use worth_relational::{GateDecl, GateLanding, InvariantScope, RefMove};
use worth_relational::{ReadView, Reader};

/// Disclosed gates, approval clauses and proof requirements for a proposal.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ApprovalReadiness {
    /// The proposed lander is distinct from every disclosed contributor
    /// on a fully known, linear, unreplayed source history.
    pub independent_publisher: bool,
    pub require_fresh_auth: bool,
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
    pub(crate) fn review_merge(
        &self,
        (target, source): (BranchId, BranchId),
        resolutions: &Resolutions,
        (reader, lander): (Reader, EntityId),
        publication: &super::proposal::Publication,
    ) -> Result<(MergeLanding, ApprovalReadiness), Error> {
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let views = self.views_of(&root, (target, source), reader)?;
        self.release_after(ReleaseFence::Views(&[&views.0, &views.1]), None, || {
            let seen = Some((reader, &views));
            let mut reviewed = self.reviewed(
                &pass,
                &root,
                (target, source),
                (resolutions, publication),
                seen,
            )?;
            let pair = (target, source);
            let readiness = self.readiness_of(&root, pair, &mut reviewed, (reader, lander))?;
            Ok((reviewed.landing, readiness))
        })
    }

    pub(super) fn readiness_of(
        &self,
        root: &DbRoot,
        (target, source): (BranchId, BranchId),
        reviewed: &mut Reviewed<'_>,
        (reader, lander): (Reader, EntityId),
    ) -> Result<ApprovalReadiness, Error> {
        let head = &root.head(target)?.snapshot.rows;
        let facts = Facts::new(&root.home_rows, head);
        let protection = facts.protection(target, root.reference(target)?.sharing.protection());
        facts.settle()?;
        let schema = &self.shared.schema;
        let policy = schema.branch_policy(protection.policy())?;
        let proposal = &reviewed.landing.preview.proposal;
        let publication = proposal.publication()?;
        let extra = &publication.terms.extra;
        let require_fresh_auth = extra.require_fresh_auth
            || publication.action.is_some_and(|a| a.requires_fresh_auth())
            || policy.is_some_and(|p| p.requires_fresh_auth());
        let additional = publication.additional();
        let Some((view, from_view)) = reviewed.views else {
            return Ok(ApprovalReadiness::default());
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
        let (from, bases) = reviewed.plan.clone();
        let movement = reviewed
            .draft
            .as_ref()
            .map_or(RefMove::Merge, |(movement, _)| *movement);
        let audience = Audience::new(lander, target, self.now()?);
        let landing = GateLanding {
            now: audience.at(),
            target,
            movement,
            actor: Some(lander),
            source_head: Some(from),
            bases: bases.clone(),
            edits: publication.edits.clone(),
        };
        let moved = match &reviewed.draft {
            Some((_, draft)) => Some(Moved::between(head, &landed(draft)?)?),
            None => None,
        };
        let mut gates = Vec::new();
        for gate in policy.into_iter().flat_map(|p| p.gates()) {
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
        let visible = &reviewed.visible;
        let landing = reviewed.draft.as_ref().map(|(_, draft)| draft);
        let touched = reviewed.inputs.touched(schema, visible, head, landing)?;
        let rules = triggered(
            policy,
            &additional,
            publication.composed(),
            visible,
            &touched,
            sides,
        )?;
        let subject = proposal.subject();
        let (authors, history, linear) = authors_of(root, subject, &bases)?;
        let authorization = BranchAuthorization::all_from(schema.policy().clone());
        let facts = Facts::new(&root.home_rows, head);
        let independent_publisher = if let worth_authz::AuthorSet::Known(ids) = &authors
            && linear
        {
            // Account disclosure covers the entire commit. A hidden row
            // edited by a disclosed actor must never change this verdict.
            let ids: Vec<_> = ids.iter().copied().collect();
            let disclosed = |v: &ReadView| -> Result<bool, Error> {
                let shown = v.disclosed_principals(&ids)?;
                Ok(shown.len() == ids.len()
                    && shown.iter().all(|f| matches!(f, DisclosedField::Value(_))))
            };
            disclosed(view)?
                && disclosed(from_view)?
                && authors.excludes(
                    lander,
                    &worth_authz::Authorizer::new(&facts, schema.policy()),
                )? == Some(true)
        } else {
            false
        };
        facts.settle()?;
        let at_source = facts.with_branch(&reviewed.inputs.source);
        let mut approvals = Vec::with_capacity(rules.len());
        for rule in rules {
            let demanded = [(rule.id(), rule.quorum())];
            let reason = history.filter(|_| rule.quorum().separates_authors());
            let progress = view.approval_progress(
                approval_key(subject, ""),
                proposal.digest().to_bytes(),
                reason,
                publication.action.is_some(),
                |approvers| {
                    let request = MergeRequest::new(audience, source, &touched)
                        .source_facts(&at_source)
                        .approved_by_all(approvers)
                        .authored_by(&authors)
                        .quorum(&demanded);
                    Ok(authorization.quorum_progress(&facts, &request)?)
                },
            );
            at_source.settle()?;
            facts.settle()?;
            approvals.push((rule.id(), progress?));
        }
        Ok(ApprovalReadiness {
            independent_publisher,
            gates,
            approvals,
            require_fresh_auth,
        })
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
        let Ok(scope) = gate.prepare(landing) else {
            return Ok(GateReadiness::Fail);
        };
        // Decided before any row is read, so no failure to read one the
        // requester may not see is told in place of the verdict.
        if !self.reads_whole(gate, scope, sides, draft)? {
            return Ok(GateReadiness::Unknown);
        }
        let rows = gate_scope(gate, scope, (draft, moved))?;
        Ok(match gate.check(landing, scope, &rows, None) {
            Ok(()) => GateReadiness::Pass,
            Err(_) => GateReadiness::Fail,
        })
    }

    /// Whether `view`'s audience reads every value `gate` decides over
    /// `scope`: only its own table's (a preview settles just the outputs
    /// its reader observes, so the rows a gate follows may stand otherwise
    /// once landed), only fields disclosed whenever their rows are, of one row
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
        if !gate.followed().is_empty() {
            return Ok(false);
        }
        let mut open = BTreeSet::new();
        for aspect in gate.reads() {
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

impl Home {
    /// Hold both input views and the output's in-memory spills until inspection returns.
    pub fn with_merge_candidate<R, E: From<Error>>(
        &self,
        proposal: &crate::ApprovalProposal,
        target_head: worth_id::CommitId,
        reader: Reader,
        choices: &worth_relational::Resolutions,
        inspect: impl FnOnce(&crate::CommitPreview) -> Result<R, E>,
    ) -> Result<R, E> {
        let (target, source, source_head) = proposal.merge_source()?;
        let pair = (target, source);
        let pass = admit::<worth_relational::PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let views = self.views_of(&root, pair, reader)?;
        if (views.0.commit(), views.1.commit()) != (target_head, source_head) {
            return Err(Error::MergePlanChanged.into());
        }
        self.release_after(
            crate::ReleaseFence::Views(&[&views.0, &views.1]),
            None,
            || {
                let reviewed = self.reviewed(
                    &pass,
                    &root,
                    pair,
                    (choices, proposal.publication()?),
                    Some((reader, &views)),
                )?;
                let (snapshot, blobs, _pins) = self.candidate_rows(reviewed)?;
                inspect(&crate::CommitPreview::merge(
                    self, &root, pair, reader, snapshot, blobs,
                ))
            },
        )
    }

    fn candidate_rows(
        &self,
        reviewed: Reviewed<'_>,
    ) -> Result<
        (
            worth_relational::Snapshot,
            worth_store::BlobStore,
            Vec<worth_store::BlobPin>,
        ),
        Error,
    > {
        let blocked = || Error::MergeConflicts {
            conflicts: reviewed.landing.preview.conflicts.len(),
        };
        let snapshot = reviewed.snapshot.ok_or_else(blocked)?;
        let (_, draft) = reviewed.draft.ok_or_else(blocked)?;
        let blobs = self.blobs().overlay();
        let cells = draft
            .changes()?
            .into_iter()
            .filter_map(|row| row.after)
            .collect::<Vec<_>>();
        let pins = worth_relational::keep_spills(&blobs, &cells)?;
        Ok((snapshot, blobs, pins))
    }
}
