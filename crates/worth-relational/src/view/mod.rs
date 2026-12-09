//! Read views: the only way rows leave relational. A view pins one root and
//! one commit of a branch and discloses rows to one audience — at the
//! head, or at a historical commit fenced by the head's rights, so a
//! revocation reaches history too. Secret fields stay sealed unless
//! explicitly revealed with the `Reveal` ability.

mod fresh_auth;
mod history;
mod naming;
mod optional;
mod probe;
mod query;
mod reveal;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_authz::{Audience, Authorizer, Disclosure, RowRef, RowShape};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, ScopeKey};

use crate::commit::DbRoot;
use crate::constraints::{aspect_key, directory_key, Facts, Placement};
use crate::git::CommitNode;
use crate::home::Holder;
use crate::rows::RowSpace;
use crate::schema::Schema;
use crate::Error;

pub(crate) use fresh_auth::nonce_key;
pub use fresh_auth::StepUp;
pub use history::RowDiff;

type ViewFacts<'a> = Facts<'a, RowSpace, RowSpace>;
pub use query::Select;
pub use reveal::RevealRequest;

/// A consistent, audience-scoped read of one commit of one branch.
#[derive(Clone)]
pub struct ReadView {
    pub(crate) schema: Schema,
    pub(crate) root: Arc<DbRoot>,
    pub(crate) branch: BranchId,
    pub(crate) selected: Arc<CommitNode>,
    pub(crate) head: Arc<CommitNode>,
    pub(crate) audience: Audience,
    /// Rows this view and its clones have projected through disclosure.
    projected: Arc<AtomicU64>,
    /// Counts the view (and each clone) as a pinned snapshot of its home.
    held: Option<Holder>,
}

impl ReadView {
    pub(crate) fn at(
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
            schema,
            root,
            branch,
            selected,
            head,
            audience,
            projected: Arc::default(),
            held: None,
        })
    }

    pub(crate) fn held(mut self, holder: Holder) -> Self {
        self.held = Some(holder);
        self
    }

    /// How many rows queries on this view (and its clones) have projected
    /// through disclosure. An indexed probe that narrows projects only its
    /// candidates; one that falls back projects every row of the aspect.
    pub fn rows_projected(&self) -> u64 {
        self.projected.load(Ordering::Relaxed)
    }

    pub(crate) fn note_projected(&self, rows: usize) {
        self.projected.fetch_add(rows as u64, Ordering::Relaxed);
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    /// The commit this view reads.
    pub fn commit(&self) -> CommitId {
        self.selected.id
    }

    pub fn audience(&self) -> Audience {
        self.audience
    }

    pub(crate) fn rows(&self) -> &RowSpace {
        &self.selected.snapshot.rows
    }

    /// Runs `read` under this view's disclosure: the selected commit's
    /// rights, fenced by the head's when the selected commit is historical.
    pub(crate) fn disclose<R>(
        &self,
        read: impl FnOnce(&Disclosure<'_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let selected = Facts::new(&self.root.home_rows, &self.selected.snapshot.rows);
        let head = Facts::new(&self.root.home_rows, &self.head.snapshot.rows);
        let read = self.disclosed_by(&selected, &head, read);
        selected.settle()?;
        head.settle()?;
        read
    }

    fn disclosed_by<R>(
        &self,
        selected: &ViewFacts<'_>,
        head: &ViewFacts<'_>,
        read: impl FnOnce(&Disclosure<'_>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let policy = self.schema.policy();
        let membership = self.root.membership.of(&self.root.home_rows)?;
        let authorizer = |facts| Authorizer::new(facts, policy).with_membership_closure(membership);
        let selected_access = authorizer(selected).access(self.audience)?;
        let disclosure = if self.selected.id == self.head.id {
            Disclosure::at_head(selected_access)
        } else {
            Disclosure::fenced(selected_access, authorizer(head).access(self.audience)?)?
        };
        read(&disclosure)
    }

    pub(crate) fn placement(&self, entity: EntityId) -> Result<Option<Placement>, Error> {
        self.rows()
            .get(&directory_key(entity))?
            .map(|row| Placement::decode(row.cell()))
            .transpose()
    }

    pub(crate) fn shape(&self, aspect: SchemaAspectId) -> Result<RowShape, Error> {
        Ok(self.schema.aspect(aspect)?.shape())
    }

    /// Whether `entity` exists and the audience may see it.
    pub fn exists(&self, entity: EntityId) -> Result<bool, Error> {
        match self.placement(entity)? {
            Some(placement) => self.may_see(entity, placement.scope),
            None => Ok(false),
        }
    }

    /// Whether the audience may see `entity` placed in `scope`, whether or
    /// not it is placed there now.
    pub(crate) fn may_see(&self, entity: EntityId, scope: ScopeKey) -> Result<bool, Error> {
        let shape = RowShape::new([]);
        self.disclose(|disclosure| {
            Ok(disclosure
                .row(RowRef::new(entity, scope), &shape)?
                .is_visible())
        })
    }

    /// The newest stamp of any row of `entity` at the selected commit, for
    /// [`Tx::expect_stamp`](crate::Tx::expect_stamp); `None` when absent or
    /// hidden.
    pub fn stamp(&self, entity: EntityId) -> Result<Option<worth_id::Stamp>, Error> {
        if !self.exists(entity)? {
            return Ok(None);
        }
        let Some(placement) = self.placement(entity)? else {
            return Ok(None);
        };
        let range = crate::rows::RowKey::entity_range(
            crate::rows::Scope::Branch,
            placement.cluster,
            entity,
        );
        Ok(self.rows().range_stamp(&range)?.newest)
    }

    /// `aspect` of `entity` as the audience sees it; `None` when absent or
    /// hidden.
    pub fn get(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<worth_authz::DisclosedRow>, Error> {
        let Some(placement) = self.placement(entity)? else {
            return Ok(None);
        };
        let Some(row) = self.rows().get(&aspect_key(placement, entity, aspect))? else {
            return Ok(None);
        };
        let shape = self.shape(aspect)?;
        self.disclose(|disclosure| {
            Ok(disclosure.project(RowRef::new(entity, placement.scope), &shape, row.cell())?)
        })
    }
}
