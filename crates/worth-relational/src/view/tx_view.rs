//! A transaction's own read view: the head it began on, from the very root
//! its writes read, disclosed to its actor for the purpose it acts for. A
//! front door judges what its writer may see through this view, never
//! through a second snapshot that a commit landing in between could move.
//!
//! Every decision a transaction makes on what its audience may see or do
//! before it seals — row visibility ([`FieldReader::visible`]), a permission
//! ([`Tx::permits`]), a branch right ([`Tx::allows_on_branch`]), a whole
//! table ([`Tx::read_table`]), a name's holder — reads its authorization
//! facts through one gate, [`Tx::with_auth_facts`]. The gate marks the
//! transaction as having disclosed, so [`Tx::refresh_authority`] refuses it
//! when a grant boundary falls between its opening and its seal; the
//! facts it reads join the tracked read set, so the writer fence re-proves
//! them. Write admission at seal, which runs after that refresh, reads
//! through [`Tx::with_facts`] instead.

use std::collections::BTreeSet;

use worth_authz::{
    Ability, Audience, Authorizer, Disclosure, GrantTarget, RebacPolicy, Rights, RowRef, RowShape,
};
use worth_id::{EntityId, TableId};

use super::{next_boundary, ReadView};
use crate::commit::{committed_facts, FieldReader, Tx};
use crate::constraints::Facts;
use crate::rows::{directory_key, directory_range, Committed, DirectoryRow, Draft, RowKey, Scope};
use crate::schema::ActionSubject;
use crate::{ConflictReason, Error};
use worth_value::Timestamp;

impl crate::commit::Validity {
    pub fn grant(&mut self, root: &crate::commit::DbRoot, actor: Audience) -> Result<(), Error> {
        self.retain(next_boundary(root, actor)?);
        Ok(())
    }
}

impl Tx {
    /// Authority on both sides of adoption, including purpose and grant
    /// windows. The parent head is fenced separately and gesture rows
    /// are checked by the settlement and disclosure gates.
    pub(crate) fn gesture_posture(
        &self,
        parent: worth_id::BranchId,
        gesture: worth_id::BranchId,
    ) -> Result<Option<[[u8; 32]; 2]>, Error> {
        let Some(actor) = self.authority.write_actor() else {
            return Ok(None);
        };
        let posture = |branch| {
            super::posture::home_authority_digest(&self.base, actor.on_branch(branch), true)
        };
        Ok(Some([posture(parent)?, posture(gesture)?]))
    }

    /// The head this transaction began on as its actor (or the principal
    /// its program transition was authorized for) observes it, from the
    /// root it began on. Refused for any other unauthenticated
    /// transaction, which discloses to no one.
    pub fn view(&self) -> Result<ReadView, Error> {
        let (session, pin) = &self.held;
        let mut view = ReadView::at(
            self.schema.clone(),
            self.base.clone(),
            self.audience()?,
            Some(self.reference.head),
        )?;
        view.held = Some((session.snapshot(), pin.clone()));
        if let Some(observed) = view.observed {
            view.observed = Some(self.rows.reads().release.get_or_init(|| observed).clone());
        }
        Ok(view)
    }

    /// A history landing may depend on both source and target authority.
    pub fn fence_group_access(&mut self, actor: Audience) -> Result<(), Error> {
        self.rows.note_disclosure();
        self.retain_boundary(next_boundary(&self.base, actor)?);
        Ok(())
    }

    pub fn retain_boundary(&mut self, until: Option<Timestamp>) {
        self.observations.validity.retain(until);
    }

    /// Fence even caught denials and a grant expiring between seal and publication.
    pub(crate) fn group_audience(&mut self) -> Result<Audience, Error> {
        let actor =
            (self.authority.write_actor()).ok_or(Error::Schema("group reads require an actor"))?;
        self.fence_group_access(actor)?;
        if !self.allows_on_branch(Ability::Enter)? {
            return Err(Error::Authz(worth_authz::Error::MissingRight {
                principal: actor.principal(),
                ability: Ability::Enter,
                target: GrantTarget::Branch(self.branch),
            }));
        }
        Ok(actor)
    }

    /// Runs `decide` over authorization facts as committed when this action
    /// began, as [`Tx::with_facts`] does, for a decision on what the
    /// audience may see or do before the commit seals. The one gate for
    /// such decisions: it marks the transaction as having disclosed, so a
    /// grant boundary between its opening and its seal refuses it.
    pub(crate) fn with_auth_facts<R>(
        &mut self,
        decide: impl FnOnce(&Facts<'_, Committed<'_>, Committed<'_>>) -> R,
    ) -> Result<R, Error> {
        auth_facts(&mut self.home, &mut self.rows, decide)
    }

    /// Whether a naming operation's audience sees a row, decided through
    /// [`Tx::with_auth_facts`] on the branch draft the operation borrows.
    pub(crate) fn naming_visibility<'a>(
        home: &'a mut Draft,
        policy: &'a RebacPolicy,
    ) -> impl FnMut(&mut Draft, Audience, RowRef) -> Result<bool, Error> + 'a {
        move |rows, audience, row| {
            let seen = visible_rows(home, rows, policy, audience, &[row])?;
            Ok(seen.first().copied().unwrap_or(false))
        }
    }

    /// Fence the placement, disclosure facts and all stored aspects of the
    /// committed subject, including aspects the action itself never writes.
    pub(crate) fn action_subject(&mut self, entity: EntityId) -> Result<ActionSubject, Error> {
        // An absent subject discloses exactly as a hidden one does.
        self.rows.note_disclosure();
        let directory = self
            .rows
            .get_committed(&directory_key(entity))?
            .ok_or(Error::UnknownEntity(entity))?;
        let placement = DirectoryRow::decode(&directory)?;
        let row = RowRef::new(entity, placement.scope);
        let subject = self.require_action_subject(row)?;
        let cluster = placement.cluster;
        self.rows
            .note_range_read(&RowKey::entity_range(Scope::Branch, cluster, entity))?;
        Ok(subject)
    }

    /// Disclosure is time-sensitive and is decided again at seal.
    pub(crate) fn require_action_subject(&mut self, row: RowRef) -> Result<ActionSubject, Error> {
        let schema = self.schema.clone();
        let actor = self.audience()?;
        self.with_auth_facts(|facts| schema.require_action_subject(facts, actor, row))?
    }

    /// Whether the audience may exercise `ability` on `entity` at the head
    /// this transaction began on: it sees the row and holds the ability
    /// there. A row it may not see answers `false` exactly as one that does
    /// not exist. The placement and every fact deciding it are read through
    /// the tracked drafts, so a revocation landing since refuses this
    /// transaction at the fence.
    pub fn permits(&mut self, ability: Ability, entity: EntityId) -> Result<bool, Error> {
        // An absent row discloses exactly as a hidden one does.
        let audience = self.audience()?;
        self.rows.note_disclosure();
        let Some(placement) = self.rows.get_committed(&directory_key(entity))? else {
            return Ok(false);
        };
        let row = RowRef::new(entity, DirectoryRow::decode(&placement)?.scope);
        let policy = self.schema.policy().clone();
        let decided = self.with_auth_facts(|facts| {
            let access = Authorizer::new(facts, &policy).access(audience)?.acting();
            let needed = Rights::NONE.with(Ability::Read).with(ability);
            Disclosure::at_head(access).allows(row, needed)
        })?;
        Ok(decided?)
    }

    /// Requires the actor to hold `ability` on `entity`, a row it sees,
    /// when this transaction's commit seals: decided as [`Tx::permits`]
    /// decides it, but at the instant the commit is sealed, so a grant or
    /// elevation that lapses after this call admits nothing, and through
    /// the tracked drafts, so a revocation landing before the fence
    /// refuses it there.
    pub fn require(&mut self, ability: Ability, entity: EntityId) {
        self.required.push((ability, entity));
    }

    /// Refuses the commit unless its audience, as of now, holds every
    /// ability [`Tx::require`] recorded; an unseen row refuses alike.
    pub(crate) fn decide_required(&mut self) -> Result<(), Error> {
        // A checked stage may be caught. Its authorization obligations
        // still belong to the enclosing attempt.
        for (ability, entity) in self.required.clone() {
            if !self.permits(ability, entity)? {
                return Err(Error::Authz(worth_authz::Error::MissingRight {
                    principal: self.audience()?.principal(),
                    ability,
                    target: GrantTarget::Entity(entity),
                }));
            }
        }
        Ok(())
    }

    /// Whether the audience holds `ability` on the transaction's branch
    /// itself, as [`ReadView::allows_on_branch`] answers it, from facts
    /// read through the tracked drafts: a grant or protection change
    /// that moves the answer since refuses this transaction at the fence,
    /// and so does a grant window that closes before the commit seals.
    pub fn allows_on_branch(&mut self, ability: Ability) -> Result<bool, Error> {
        self.rows.note_disclosure();
        let audience = self.audience()?;
        let (policy, branch) = (self.schema.policy().clone(), self.branch);
        let decided = self.with_auth_facts(|facts| {
            let access = Authorizer::new(facts, &policy).access(audience)?;
            Ok::<_, worth_authz::Error>(access.check_branch(ability, branch).is_allowed())
        })?;
        Ok(decided?)
    }

    /// Records that this transaction read every row of `table` through
    /// its [`view`](Self::view), as its audience sees them: which rows the
    /// table holds, every cell of each, and every authorization fact
    /// deciding whether the audience sees each, all as the head it began
    /// on holds them. A commit that adds, removes, moves or changes any
    /// row of the table since, or changes who may see one, refuses this
    /// one at the fence, so a scan of the table never rebases onto a head
    /// whose rows, or whose authority over them, it did not read. Costs
    /// one visibility decision per row of the table.
    pub fn read_table(&mut self, table: TableId) -> Result<(), Error> {
        let mut placed = Vec::new();
        self.rows
            .scan_committed(&directory_range(table), |key, cell| {
                placed.push(DirectoryRow::decode(cell).map(|at| (key.entity(), at)));
            })?;
        self.rows.note_table_scan(placed.len());
        let placed = placed.into_iter().collect::<Result<Vec<_>, _>>()?;
        let clusters: BTreeSet<_> = placed.iter().map(|(_, at)| at.cluster).collect();
        for cluster in clusters {
            let rows = RowKey::tables_range(Scope::Branch, cluster, [table, table]);
            self.rows.note_range_read(&rows)?;
        }
        let rows: Vec<_> = (placed.iter())
            .map(|(entity, at)| RowRef::new(*entity, at.scope))
            .collect();
        self.field_reader()?.decide_rows(&rows).map(drop)
    }

    /// An input and the output it determines can have different grants.
    /// Rechecking the output alone cannot protect a lapsed input. Use the
    /// same grant boundaries as pinned reads, on this attempt's own root.
    pub fn refresh_authority(&mut self, now: Timestamp) -> Result<(), Error> {
        let opening = self.audience()?;
        // A blind write first checks authority at seal. A disclosed input
        // also depends on the window in which the transaction opened.
        let disclosed = self.rows.reads().disclosure;
        let start = if disclosed {
            now.min(opening.at())
        } else {
            now
        };
        let boundary = next_boundary(&self.base, opening.as_of(start))?;
        if disclosed && boundary.is_some_and(|at| at <= now.max(opening.at())) {
            return Err(Error::Conflict(ConflictReason::ReadSetChanged));
        }
        // Waiting for another writer can cross a boundary even if the
        // action made no volatile observation and sealed immediately.
        self.retain_boundary(boundary);
        self.refresh_probe_authority(now);
        self.authority = self.authority.as_of(now);
        Ok(())
    }

    /// Who this transaction discloses to: its actor, or the principal its
    /// program transition was authorized for.
    pub(crate) fn audience(&self) -> Result<Audience, Error> {
        (self.authority.disclosure_audience()).ok_or(Error::Schema(
            "an unauthenticated transaction has no audience to disclose to",
        ))
    }
}

/// The gate behind [`Tx::with_auth_facts`], for a reader that already
/// borrows the transaction's drafts.
fn auth_facts<R>(
    home: &mut Draft,
    rows: &mut Draft,
    decide: impl FnOnce(&Facts<'_, Committed<'_>, Committed<'_>>) -> R,
) -> Result<R, Error> {
    rows.note_disclosure();
    committed_facts(home, rows, decide)
}

/// Whether `audience` sees each of `rows` at the head.
fn visible_rows(
    home: &mut Draft,
    rows: &mut Draft,
    policy: &RebacPolicy,
    audience: Audience,
    refs: &[RowRef],
) -> Result<Vec<bool>, Error> {
    let decided = auth_facts(home, rows, |facts| {
        let disclosure = Disclosure::at_head(Authorizer::new(facts, policy).access(audience)?);
        (refs.iter())
            .map(|row| Ok(disclosure.row(*row, &RowShape::new([]))?.is_visible()))
            .collect::<Result<Vec<_>, worth_authz::Error>>()
    })?;
    Ok(decided?)
}

impl FieldReader<'_> {
    /// Whether the audience may see `entity` where the opening head places
    /// it, or, when that head lacks it, where this draft does: a row merged
    /// in from a source is judged by the scope it lands in. Its placement,
    /// including a negative lookup, and every committed authorization fact
    /// deciding it are read through the tracked drafts, so a commit that
    /// moves, deletes or hides the row since, or changes who may see it,
    /// refuses this one at the fence.
    pub fn visible(&mut self, entity: EntityId) -> Result<bool, Error> {
        self.rows.note_disclosure();
        let Some(placement) = self.placed(entity)? else {
            return Ok(false);
        };
        self.decide_rows(&[RowRef::new(entity, placement.scope)])
            .map(|visible| visible.first().copied().unwrap_or(false))
    }

    /// Field decisions on the opening placement. Track the facts behind
    /// field-specific grants as well as the row's visibility.
    pub fn disclosed_aspects(
        &mut self,
        entity: EntityId,
        aspects: &[worth_id::SchemaAspectId],
    ) -> Result<Option<Vec<bool>>, Error> {
        // An absent row discloses exactly as a hidden one does. A live
        // placement absent on the committed basis is our own birth.
        self.rows.note_disclosure();
        if !self.exists(entity)? {
            return Ok(None);
        }
        let release = self.schema.rechecks_rows().then(|| {
            self.rows
                .reads()
                .release
                .get_or_init(Default::default)
                .clone()
        });
        let Some(mut shown) = self.opening_aspects(entity, aspects, release.as_deref())? else {
            return Ok(None);
        };
        for (&aspect, visible) in aspects.iter().zip(&mut shown) {
            for &link in self.schema.pick_links(aspect) {
                if !*visible {
                    break;
                }
                *visible = match self.get(entity, link)?.as_deref() {
                    Some([worth_value::Value::Entity(owner)]) => self.visible(*owner)?,
                    _ => false,
                };
            }
        }
        Ok(Some(shown))
    }

    // Candidate selection uses isolated evidence. Publication re-discloses
    // the predicate. Only visible hits reach the caller's tracked row reads.
    pub(crate) fn opening_aspects(
        &mut self,
        entity: EntityId,
        aspects: &[worth_id::SchemaAspectId],
        release: Option<&worth_authz::DisclosureReads>,
    ) -> Result<Option<Vec<bool>>, Error> {
        self.rows.note_disclosure();
        let Some(at) = self.rows.get_committed(&directory_key(entity))? else {
            return Ok(Some(vec![true; aspects.len()]));
        };
        let row = RowRef::new(entity, DirectoryRow::decode(&at)?.scope);
        let (schema, audience) = (self.schema, self.audience);
        auth_facts(self.home, self.rows, |facts| {
            let disclosure =
                Disclosure::at_head(Authorizer::new(facts, schema.policy()).access(audience)?);
            let disclosure = match release {
                Some(reads) => disclosure.recording(reads),
                None => disclosure,
            };
            if !disclosure.row(row, &RowShape::new([]))?.is_visible() {
                return Ok(None);
            }
            let mut allowed = Vec::with_capacity(aspects.len());
            for &aspect in aspects {
                let shape = schema.aspect(aspect)?.shape();
                let grant = disclosure.row(row, &shape)?;
                allowed
                    .push((0..shape.len()).all(|i| grant.optional(i, || Some(())).influence_bit()));
            }
            Ok(Some(allowed))
        })?
    }

    /// Whether the audience sees each of `rows` at the head, every fact
    /// deciding it read through the tracked drafts.
    pub(crate) fn decide_rows(&mut self, rows: &[RowRef]) -> Result<Vec<bool>, Error> {
        visible_rows(
            self.home,
            self.rows,
            self.schema.policy(),
            self.audience,
            rows,
        )
    }
}

impl crate::commit::Prepared {
    /// Validate this submission against the preceding accepted root.
    pub fn admit_on_root(
        &self,
        root: &crate::commit::DbRoot,
        at: Option<worth_value::Timestamp>,
    ) -> Result<Option<(crate::commit::RootDelta, Option<crate::git::Snapshot>)>, crate::Error>
    {
        if let (Some(actor), Some(at)) = (self.probe_audience(), at) {
            self.observations
                .probe_boundary
                .set(next_boundary(root, actor.as_of(at))?);
        }
        crate::commit::admit_prepared(root, self, at)
    }
}
