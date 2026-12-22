//! Immutable approval inputs. The fence rebuilds the digest from the actual
//! edits, including tag comparisons and every protection bit.
use crate::Error;
use std::collections::BTreeSet;
use std::num::NonZeroU8;
use worth_authz::{
    ApprovalFreshness, ApprovalSubject, BranchProtection, IntentDigest, PublicationEdit,
    PublicationEdits, QuorumExpr, RefOrigin, RuleId,
};
use worth_id::{BranchId, CommitId, Derivation, Domain, EntityId, HomeId, Stamp};
use worth_merge::ApprovalDigest;
use worth_relational::{
    ActionPlan, ApprovalDecl, ApprovalTouch, BranchSharingRow, Reader, Resolutions,
};
use worth_relational::{RowKey, RowSpace};

/// What one publication applies beside its landing, and the row stamps on
/// the target it rests on.
pub(crate) struct Edits {
    pub(crate) reader: Reader,
    pub(crate) edits: Vec<PublicationEdit>,
    pub(crate) expected: Vec<(EntityId, Option<Stamp>)>,
}

/// Additional mandatory clauses. There is no bypass or replacement mode.
#[derive(Clone, Debug, Default)]
// v2-guard: plain-data
pub struct ExtraClauses {
    groups: Vec<(RuleId, EntityId, NonZeroU8, bool)>,
    pub require_fresh_auth: bool,
}

impl ExtraClauses {
    #[must_use]
    pub fn group(
        mut self,
        id: RuleId,
        group: EntityId,
        count: NonZeroU8,
        distinct_from_authors: bool,
    ) -> Self {
        self.groups.push((id, group, count, distinct_from_authors));
        self
    }

    pub(crate) fn rules(&self) -> Vec<ApprovalDecl> {
        self.groups
            .iter()
            .map(|&(id, group, count, distinct_from_authors)| {
                ApprovalDecl::new(
                    id,
                    ApprovalTouch::Always,
                    QuorumExpr::Group {
                        group,
                        count,
                        distinct_from_authors,
                    },
                )
            })
            .collect()
    }
}

/// Exact heads by default. An optional application intent is in addition
/// to the native edit list and resolutions, never a substitute for them.
#[derive(Clone, Debug, Default)]
// v2-guard: plain-data
pub struct BranchIntent {
    pub source_pinned: bool,
    pub extra: ExtraClauses,
    pub payload: Option<IntentDigest>,
}

#[derive(Clone, Debug)]
pub(crate) struct Publication {
    pub terms: BranchIntent,
    /// What the target's gates read of this publication.
    pub edits: PublicationEdits,
    sealed: [u8; 32],
    pub refs_only: bool,
    pub action: Option<ActionPlan>,
}

fn origin(value: RefOrigin) -> u64 {
    match value {
        RefOrigin::BranchHead => 0,
        RefOrigin::LandedCommit => 1,
    }
}

impl Publication {
    pub fn new(terms: &BranchIntent, asked: Option<&Edits>, refs_only: bool) -> Self {
        let (edits, expected) = asked.map_or((&[][..], &[][..]), |e| (&e.edits, &e.expected));
        let mut hash = Derivation::new(Domain::MergePlan)
            .framed(b"edits")
            .u64(u64::from(refs_only));
        for edit in edits {
            hash = match edit {
                PublicationEdit::Pin {
                    name,
                    origin: at,
                    protection,
                } => hash
                    .framed(b"pin")
                    .framed(name.as_bytes())
                    .u64(origin(*at))
                    .u64(BranchSharingRow::of(*protection).bits()),
                PublicationEdit::Tag {
                    slot,
                    expected,
                    origin: at,
                } => {
                    let hash = hash.framed(b"tag").u64(u64::from(*slot)).u64(origin(*at));
                    match expected {
                        None => hash.u64(0),
                        Some(id) => hash.u64(1).fixed(&id.to_bytes()),
                    }
                }
                PublicationEdit::Share { branch, protection } => hash
                    .framed(b"share")
                    .u64(branch.get())
                    .u64(u64::from(protection.is_some()))
                    .u64(
                        BranchSharingRow::of(protection.unwrap_or(BranchProtection::open())).bits(),
                    ),
            };
        }
        for (entity, stamp) in expected {
            hash = hash.framed(b"expect").fixed(&entity.to_le_bytes());
            hash = match stamp {
                None => hash.u64(0),
                Some(at) => hash
                    .u64(1)
                    .u64(u64::from(at.epoch().get()))
                    .u64(at.seq().get()),
            };
        }
        Self {
            terms: terms.clone(),
            edits: edits.into(),
            sealed: hash.finish(),
            refs_only,
            action: None,
        }
    }

    /// Whether the landing also edits other refs.
    pub fn composed(&self) -> bool {
        !self.edits.is_empty()
    }

    pub fn additional(&self) -> Vec<ApprovalDecl> {
        let mut rules = self.terms.extra.rules();
        rules.extend(self.action.map(|a| a.rule()));
        rules
    }

    pub fn proposal(
        &self,
        home: HomeId,
        (target, source): (BranchId, BranchId),
        (target_head, source_head): (CommitId, CommitId),
        resolutions: &Resolutions,
        contribution: Option<(&[CommitId], &RowSpace, &BTreeSet<RowKey>)>,
    ) -> Result<ApprovalProposal, Error> {
        let choices = resolutions
            .plan(home, target_head, source_head, &[])?
            .resolutions_digest();
        let mut hash = Derivation::new(Domain::MergePlan)
            .framed(b"publication")
            .u64(target.get())
            .u64(source.get())
            .fixed(&source_head.to_bytes())
            .fixed(choices.as_bytes())
            .fixed(&self.sealed);
        let freshness = if self.terms.source_pinned {
            hash = hash.framed(b"source");
            // Rewinding the target can introduce authors without moving the
            // source. Unrelated advances leave this common frontier intact.
            if target != source {
                let (bases, head, keys) = contribution.ok_or(Error::MergePlanChanged)?;
                for base in bases.iter().collect::<BTreeSet<_>>() {
                    hash = hash.framed(b"base").fixed(&base.to_bytes());
                }
                // A choice cannot silently resolve a new conflict after
                // an edit to its target. Preview uses only disclosed keys.
                for key in keys.iter().filter(|key| resolutions.choice(key).is_some()) {
                    hash = hash
                        .framed(b"resolution")
                        .framed(worth_value::encode_column(key)?.as_bytes());
                    if let Some(row) = head.get(key)? {
                        hash = hash
                            .u64(1)
                            .framed(worth_value::encode_column(row.cell())?.as_bytes());
                    } else {
                        hash = hash.u64(0);
                    }
                }
            }
            ApprovalFreshness::SourcePinned
        } else {
            hash = hash.framed(b"exact").fixed(&target_head.to_bytes());
            ApprovalFreshness::ExactHeads { target_head }
        };
        if let Some(action) = self.action {
            hash = hash.framed(b"action").fixed(&action.input_digest());
        }
        let extra = &self.terms.extra;
        hash = hash.u64(u64::from(extra.require_fresh_auth)).framed(
            self.terms
                .payload
                .as_ref()
                .map_or(&[][..], |p| p.as_bytes()),
        );
        for (id, group, count, separate) in &extra.groups {
            hash = hash
                .u64(u64::from(id.get()))
                .fixed(&group.to_le_bytes())
                .u64(u64::from(count.get()))
                .u64(u64::from(*separate));
        }
        Ok(ApprovalProposal {
            subject: ApprovalSubject::BranchSource {
                target,
                source,
                source_head,
                freshness,
            },
            digest: ApprovalDigest::from_bytes(hash.finish()),
            operation: Operation::Branch(self.clone(), resolutions.clone()),
        })
    }
}

impl Default for Publication {
    fn default() -> Self {
        Self::new(&BranchIntent::default(), None, false)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Operation {
    Action(ActionPlan),
    Branch(Publication, Resolutions),
}

/// A previewed operation. Votes and proof challenges share the same digest.
#[derive(Clone, Debug)]
pub struct ApprovalProposal {
    subject: ApprovalSubject,
    digest: ApprovalDigest,
    pub(crate) operation: Operation,
}

impl ApprovalProposal {
    pub fn action(branch: BranchId, action: ActionPlan, digest: ApprovalDigest) -> Self {
        Self {
            subject: action.subject(branch),
            digest,
            operation: Operation::Action(action),
        }
    }

    pub(crate) fn merge_source(&self) -> Result<(BranchId, BranchId, CommitId), Error> {
        match self.subject {
            ApprovalSubject::BranchSource {
                target,
                source,
                source_head,
                ..
            } => Ok((target, source, source_head)),
            _ => Err(Error::MergePlanChanged),
        }
    }

    pub(crate) fn publication(&self) -> Result<&Publication, Error> {
        match &self.operation {
            Operation::Branch(publication, _) => Ok(publication),
            Operation::Action(_) => Err(Error::StalePlan),
        }
    }
    pub fn subject(&self) -> ApprovalSubject {
        self.subject
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.digest
    }
    pub fn intent(&self) -> IntentDigest {
        IntentDigest::new(self.digest.to_bytes())
    }
}
