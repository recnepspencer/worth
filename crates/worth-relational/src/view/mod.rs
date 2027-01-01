//! Read views: the only way rows leave relational. A view pins one root and
//! one commit of a branch and discloses rows to one audience — at the
//! head, or at a historical commit fenced by the head's rights, so a
//! revocation reaches history too. Secret fields stay sealed unless
//! explicitly revealed with the `Reveal` ability.

mod access;
mod branch_condition;
mod branch_rights;
mod causal;
mod class_owner;
mod commit_meta;
mod diff;
mod diff_scope;
mod fields;
mod footprint;
mod selected;
mod selector;
pub use selector::{Selector, SelectorSource};
mod fresh_auth;
mod group;
mod history;
pub(crate) use history::HistoryStep;
mod landing;
mod lookup;
mod merge;
mod merge_question;
mod merge_visibility;
mod naming;
mod ordered_scan;
mod posture;
mod probe;
mod query;
mod release;
mod reveal;
mod settled;
mod tx_view;
mod walks;
mod witnessed;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_authz::{Audience, Authorizer, Disclosure, RowRef, RowShape};
use worth_id::{usize_to_u64, BranchId, CommitId, EntityId, SchemaAspectId, ScopeKey};

use crate::commit::{DbRoot, SnapshotPin, SnapshotPins};
use crate::constraints::Facts;
use crate::git::CommitNode;
use crate::lifecycle::Holder;
use crate::rows::{RowCursor, RowSpace};
use crate::schema::Schema;
use crate::Error;

pub use access::AccessCache;
pub use branch_condition::{require_branch_unmoved, ExpectedSharingToken};
pub use branch_rights::require_branch_right;
pub use causal::{CausalField, DerivedCauseTree, ImpactReport};
pub use class_owner::ClassOwner;
pub use commit_meta::DisclosedCommit;
pub use diff::{AspectChange, RowDiff};
pub use diff_scope::reached;
pub use fields::{disclosable, DisclosedFields, MemoDeadline};
pub use footprint::WatchFootprint;
pub use fresh_auth::StepUp;
pub use landing::{LandedRow, Landing};
pub(crate) use lookup::DisclosedLookup;
pub use merge::FieldMerge;
pub use ordered_scan::{OrderedRows, OrderedScan};
pub use posture::AuthorityPosture;
pub use posture::{next_boundary, posture_lanes, posture_of, relation_bound, upcoming};

type ViewFacts<'a> = Facts<'a, RowCursor<'a>, RowCursor<'a>>;
pub use reveal::{RevealAuthorization, RevealRequest};
use selected::Selected;
pub use walks::{EdgeChangeKind, EdgeDiff};

/// A consistent, audience-scoped read of one commit of one branch.
pub struct ReadView {
    pub(crate) schema: Schema,
    pub(crate) root: Arc<DbRoot>,
    pub(crate) branch: BranchId,
    pub(crate) selected: Selected,
    pub(crate) head: Arc<CommitNode>,
    // A merge substitutes candidate rows without publishing a new relation epoch.
    merged: bool,
    pub(crate) preview_diffs: settled::PreviewDiffs,
    /// Whether [`Self::relation_epoch`] names what decides these rows. A
    /// merge candidate borrows its target's, and may have moved past it.
    certified: bool,
    pub(crate) audience: Audience,
    /// Rows this view and its clones have projected through disclosure.
    projected: Arc<AtomicU64>,
    access: Option<Arc<AccessCache>>,
    observed: Option<Arc<worth_authz::DisclosureReads>>,
    /// Rows of those its audience observes.
    disclosed: Arc<AtomicU64>,
    /// Row-tree nodes diffs on this view and its clones have entered.
    entered: Arc<AtomicU64>,
    /// Aspects field reads on this view and its clones have disclosed.
    aspects_read: Arc<AtomicU64>,
    witness_postings: Arc<AtomicU64>,
    table_scans: Arc<AtomicU64>,
    deadlines: Option<Arc<fields::Deadlines>>,
    deadline_sources: Option<Arc<fields::DeadlineSources>>,
    /// Counts the view (and each clone) as a pinned snapshot of its home.
    held: Option<(Holder, Arc<SnapshotPin>)>,
}

impl ReadView {
    /// The same snapshot, pin and evidence as `self`: only this module's
    /// own answers (a revision, a separate answer) derive one, so a reader
    /// never holds two handles on one fence.
    fn share(&self) -> Self {
        Self {
            schema: self.schema.clone(),
            root: self.root.clone(),
            branch: self.branch,
            selected: self.selected.clone(),
            head: self.head.clone(),
            merged: self.merged,
            preview_diffs: Default::default(),
            certified: self.certified,
            audience: self.audience,
            projected: self.projected.clone(),
            access: self.access.clone(),
            observed: self.observed.clone(),
            disclosed: self.disclosed.clone(),
            entered: self.entered.clone(),
            aspects_read: self.aspects_read.clone(),
            witness_postings: self.witness_postings.clone(),
            table_scans: self.table_scans.clone(),
            deadlines: self.deadlines.clone(),
            deadline_sources: self.deadline_sources.clone(),
            held: self.held.clone(),
        }
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }
    pub fn at_head(&self) -> bool {
        self.is_head(&self.selected)
    }
    // A merge candidate and its published target share a commit ID.
    fn is_head(&self, commit: &CommitNode) -> bool {
        if self.merged {
            std::ptr::eq(commit, self.head.as_ref())
        } else {
            commit.id == self.head.id
        }
    }
    pub fn observes_root(&self, root: &Arc<DbRoot>) -> bool {
        Arc::ptr_eq(&self.root, root)
    }
    pub fn rewinds(&self) -> Result<u64, Error> {
        Ok(self.root.reference(self.branch)?.rewinds)
    }
    pub fn reporter_stamp(&self) -> Result<worth_id::Stamp, Error> {
        Ok(self
            .root
            .home_rows
            .get(&crate::constraints::principal_key(
                self.audience.principal(),
            ))?
            .ok_or(Error::Corrupt("missing reporter registration"))?
            .stamp())
    }

    pub fn at(
        schema: Schema,
        root: Arc<DbRoot>,
        audience: Audience,
        commit: Option<CommitId>,
    ) -> Result<Self, Error> {
        let branch = audience.branch();
        let head = root.head(branch)?.clone();
        let selected = match commit {
            Some(commit) => root.branch_commit(branch, commit)?,
            None => head.clone(),
        };
        Ok(Self {
            observed: schema.rechecks_rows().then(Arc::default),
            schema,
            root,
            branch,
            selected: Selected::new(selected),
            head,
            merged: false,
            preview_diffs: Default::default(),
            certified: true,
            audience,
            projected: Arc::default(),
            access: None,
            disclosed: Arc::default(),
            entered: Arc::default(),
            aspects_read: Arc::default(),
            witness_postings: Arc::default(),
            table_scans: Arc::default(),
            deadlines: None,
            deadline_sources: None,
            held: None,
        })
    }

    pub fn held(
        mut self,
        holder: Holder,
        pins: &Arc<SnapshotPins>,
        access: Arc<AccessCache>,
    ) -> Result<Self, Error> {
        self.access = Some(access);
        self.held = Some((holder, pins.retain(Some(self.commit()), None)?));
        Ok(self)
    }

    /// Physical work across this view and its clones, including hidden
    /// candidates and internal validation. For operators only.
    pub fn rows_projected(&self) -> u64 {
        self.projected.load(Ordering::Relaxed)
    }

    /// Rows shown to the audience. Internal comparisons must not change
    /// this reader-visible count when an undisclosed row moves.
    pub fn rows_disclosed(&self) -> u64 {
        self.disclosed.load(Ordering::Relaxed)
    }

    fn note_projected(&self, rows: usize, disclosed: usize) {
        self.projected
            .fetch_add(usize_to_u64(rows), Ordering::Relaxed);
        self.disclosed
            .fetch_add(usize_to_u64(disclosed), Ordering::Relaxed);
    }

    /// How many row-tree nodes diffs on this view (and its clones) have
    /// entered: a diff skips every subtree its two commits share, so two
    /// commits `k` rows apart cost O(k log N) whatever the rows they share.
    pub fn nodes_entered(&self) -> u64 {
        self.entered.load(Ordering::Relaxed)
    }

    fn note_entered(&self, nodes: usize) {
        self.entered
            .fetch_add(usize_to_u64(nodes), Ordering::Relaxed);
    }

    /// How many entries the commit's row tree holds: one per entity for
    /// all its branch aspects together, one per other row (placements,
    /// relation edges, indexes and the home's own rows).
    pub fn row_entries(&self) -> usize {
        self.rows().entries()
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    /// The commit this view reads.
    pub fn commit(&self) -> CommitId {
        self.selected.id
    }

    /// The last commit that changed a policy edge, a path predicate's
    /// aspect or an existing entity's placement. Under one posture and
    /// epoch, unchanged rows disclose alike. Ordinary adjacency can differ.
    pub fn relation_epoch(&self) -> CommitId {
        self.selected.relation_epoch
    }

    pub fn audience(&self) -> Audience {
        self.audience
    }

    pub(crate) fn rows(&self) -> &RowSpace {
        &self.selected.snapshot.rows
    }

    /// Runs `read` under this view's disclosure: the selected commit's
    /// rights, fenced by the head's when the selected commit is historical.
    pub fn disclose<R>(
        &self,
        read: impl FnOnce(&Disclosure<'_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.disclose_commit_in(&self.selected, false, read)
    }

    /// A historical projection uses that commit's facts and still honors
    /// revocations at the view's branch head.
    fn disclose_commit<R>(
        &self,
        commit: &CommitNode,
        read: impl FnOnce(&Disclosure<'_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.disclose_commit_in(commit, false, read)
    }

    pub(super) fn disclose_commit_in<R>(
        &self,
        commit: &CommitNode,
        acting: bool,
        read: impl FnOnce(&Disclosure<'_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let home = RowCursor::new(&self.root.home_rows);
        let selected_rows;
        let head_rows = RowCursor::new(&self.head.snapshot.rows);
        let head = self.head_facts(&home, &head_rows)?;
        let read = if self.is_head(commit) {
            self.disclosed_by(&head, None, acting, read)
        } else {
            selected_rows = RowCursor::new(&commit.snapshot.rows);
            let selected = Facts::new(&home, &selected_rows);
            let read = self.disclosed_by(&selected, Some(&head), acting, read);
            selected.settle()?;
            read
        };
        head.settle()?;
        read
    }

    /// Runs `read` under the disclosure `rows` would give this view's
    /// audience as its branch's head: rows no commit holds yet, such as
    /// those a merge would land.
    pub fn disclose_over<R>(
        &self,
        rows: &RowSpace,
        read: impl FnOnce(&Disclosure<'_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let home = RowCursor::new(&self.root.home_rows);
        let branch = RowCursor::new(rows);
        let facts = Facts::new(&home, &branch);
        let read = self.disclosed_by(&facts, None, false, read);
        facts.settle()?;
        read
    }

    /// `read` under the rights `selected` grants, fenced by those of
    /// `head` when the selected rows are not the head's.
    fn disclosed_by<R>(
        &self,
        selected: &ViewFacts<'_>,
        head: Option<&ViewFacts<'_>>,
        acting: bool,
        read: impl FnOnce(&Disclosure<'_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let policy = self.schema.policy();
        let membership = self.root.membership.of(&self.root.home_rows)?;
        let open = |facts| -> Result<_, worth_authz::Error> {
            let access = Authorizer::new(facts, policy)
                .with_membership_closure(membership)
                .access(self.audience)?;
            Ok(if acting { access.acting() } else { access })
        };
        let selected_access = open(selected)?;
        let disclosure = match head {
            None => Disclosure::at_head(selected_access),
            Some(head) => Disclosure::fenced(selected_access, open(head)?)?,
        };
        match &self.observed {
            Some(observed) => read(&disclosure.recording(observed)),
            None => read(&disclosure),
        }
    }

    /// The disclosure shape of `aspect`; presence has no fields, so it
    /// discloses exactly whether the audience sees the entity.
    pub fn shape(&self, aspect: SchemaAspectId) -> Result<RowShape, Error> {
        if aspect == crate::rows::PRESENCE {
            return Ok(RowShape::new([]));
        }
        if self.schema.measured(aspect) {
            return Err(Error::UnknownAspect(aspect));
        }
        Ok(self.schema.aspect(aspect)?.shape())
    }

    /// Whether `entity` exists and the audience may see it.
    pub fn exists(&self, entity: EntityId) -> Result<bool, Error> {
        if !self.tracks_deadlines() || !self.schema.deadlines().contains_key(&entity.table()) {
            return Ok(matches!(self.locate(entity)?, DisclosedLookup::Visible(_)));
        }
        self.disclose(|disclosure| {
            let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)? else {
                return Ok(false);
            };
            let bundle = self.rows().bundle(&at.key(crate::rows::PRESENCE))?;
            self.collect_deadline(disclosure, at.row(), bundle.as_deref())?;
            Ok(true)
        })
    }

    /// Whether the audience may see `entity` placed in `scope`, whether or
    /// not it is placed there now.
    pub fn may_see(&self, entity: EntityId, scope: ScopeKey) -> Result<bool, Error> {
        let shape = RowShape::new([]);
        self.disclose(|disclosure| {
            Ok(disclosure
                .row(RowRef::new(entity, scope), &shape)?
                .is_visible())
        })
    }

    /// `aspect` of `entity` as the audience sees it; `None` when absent or
    /// hidden.
    pub fn get(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<worth_authz::DisclosedRow>, Error> {
        let shape = self.shape(aspect)?;
        self.disclose(|disclosure| {
            Ok(
                match self.projected((entity, aspect), &shape, disclosure)? {
                    DisclosedLookup::Visible(row) => {
                        if matches!(row.field(0), Some(worth_authz::DisclosedField::Value(_))) {
                            self.reduction_deadlines(entity, aspect)?;
                        }
                        Some(row)
                    }
                    DisclosedLookup::Hidden => None,
                },
            )
        })
    }
}

impl ReadView {
    /// Resolve an occupied key on this exact head, behind its owner's fence.
    pub fn group_subject(
        &self,
        table: worth_id::TableId,
        owner: EntityId,
        values: Vec<worth_value::Value>,
    ) -> Result<Option<EntityId>, Error> {
        let (_, group) = self
            .schema
            .groups()
            .find(|(_, g)| g.table() == table && g.owner == owner.table())
            .ok_or(Error::Schema("unknown managed group"))?;
        if !self.exists(owner)? {
            return Ok(None);
        }
        let key = crate::schema::GroupInputs::encode(&values)?;
        let row = self.rows().get(&group.address(owner, &key))?;
        Ok(group.prior(row.as_ref().map(|r| r.cell()), &key)?.0)
    }
}

impl ReadView {
    /// The member's occupied component in this disclosed root, if mobile.
    pub fn component_of(
        &self,
        table: worth_id::TableId,
        member: EntityId,
    ) -> Result<Option<(EntityId, EntityId)>, Error> {
        let (_, g) = self
            .schema
            .groups()
            .find(|(_, g)| g.table() == table && g.row == member.table() && g.components.is_some())
            .ok_or(Error::Schema("unknown component declaration"))?;
        if !self.exists(member)? {
            return Ok(None);
        }
        let Some(posting) = self.rows().get(&g.reverse(member))? else {
            return Ok(None);
        };
        let (owner, label) = g.component_address(posting.cell())?;
        Ok(self.exists(owner)?.then_some((owner, label)))
    }
}
