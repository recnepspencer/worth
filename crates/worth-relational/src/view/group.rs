//! A whole class must be visible at both endpoints before reading any measure.
use super::{posture_of, DisclosedLookup, MemoDeadline, ReadView};
use crate::derived::{Read, Target};
use crate::kernel::{follow_output, DeadlineSource};
use crate::rows::in_range;
use crate::schema::IndexDecl;
use crate::Error;
use std::sync::Arc;
use worth_authz::Ability;
use worth_id::EntityId;
use worth_value::{decode_admitted, DecodeBudget, Value, Whole, WorthSummary};

impl ReadView {
    pub(crate) fn tracks_reductions(&self) -> bool {
        self.tracks_deadlines()
            && !self.schema.deadlines().is_empty()
            && self.schema.has_reductions()
    }

    /// Replay the recorded addresses of a disclosed output. Deadlines are
    /// sampled from this selection, never from an earlier equal answer.
    pub(super) fn reduction_deadlines(
        &self,
        entity: EntityId,
        output: worth_id::SchemaAspectId,
    ) -> Result<(), Error> {
        let active = self.tracks_reductions();
        if !active {
            return Ok(());
        }
        let Some((number, _)) = self.schema.producer(output) else {
            return Ok(());
        };
        self.record_deadline(MemoDeadline::Output(entity, output))?;
        if self.deadlines.is_none() {
            return Ok(());
        }
        // Only the output belongs to the recording. Dependencies reached
        // through it are selected afresh on every replay.
        let selected = Self {
            deadline_sources: None,
            ..self.share()
        };
        let head = self
            .root
            .derived
            .entry(self.branch)
            .filter(|entry| entry.head() == self.commit());
        let root = Target::root(number, entity);
        let mut seen = std::collections::BTreeSet::from([root]);
        let mut pending = vec![root];
        while let Some(target) = pending.pop() {
            let mut visit = |read: &Read| {
                match read {
                    Read::Output { target, .. } => {
                        let visited = !seen.insert(*target);
                        if follow_output(active, DeadlineSource::Settled { visited }) {
                            pending.push(*target);
                        }
                    }
                    Read::Region { region } => selected.region_deadlines(region)?,
                    Read::Row { .. } | Read::Range(_) => {}
                }
                Ok(())
            };
            if let Some(entry) = head
                && entry.visit_reads(target, &mut visit)?
            {
                continue;
            }
            self.causal_state()?.visit_reads(target, visit)?;
        }
        Ok(())
    }

    fn region_deadlines(&self, region: &crate::regions::RowRegion) -> Result<(), Error> {
        use crate::regions::Extent;
        let Extent::Reduction(owner, key) = &region.extent else {
            return Ok(());
        };
        self.collect_selected(std::iter::once(*owner))?;
        self.group_deadline(*owner, region.lane.aspect(), key)
    }

    pub(super) fn group_deadline(
        &self,
        owner: EntityId,
        aspect: worth_id::SchemaAspectId,
        key: &[u8],
    ) -> Result<(), Error> {
        if self.deadlines.is_none()
            || !self
                .schema
                .deadlines()
                .contains_key(&self.schema.aspect(aspect)?.table())
        {
            return Ok(());
        }
        let slot = self.schema.group_slot(aspect)?;
        // A replay has only the logical address. Recheck disclosure before
        // collecting any deadline from independently placed members.
        if self.schema.reduction(aspect)?.reference_owner.is_some()
            && (!self.exists(owner)? || !self.members_visible(self, slot, aspect, owner, key)?)
        {
            return Ok(());
        }
        self.disclosed_group_deadlines(slot, owner, aspect, key)
    }

    fn disclosed_group_deadlines(
        &self,
        slot: usize,
        owner: EntityId,
        aspect: worth_id::SchemaAspectId,
        key: &[u8],
    ) -> Result<(), Error> {
        let Some(display) = &self.deadlines else {
            return Ok(());
        };
        let table = self.schema.aspect(aspect)?.table();
        let Some(&deadline) = self.schema.deadlines().get(&table) else {
            return Ok(());
        };
        let plan = self.schema.reduction(aspect)?;
        if plan.reference_owner.is_some() {
            // Equal totals may have different contributors. Only the group
            // address belongs in the memo, so rediscover current members.
            let selected = Self {
                deadline_sources: None,
                ..self.share()
            };
            return self
                .selected
                .snapshot
                .indexes
                .reduction_index(&self.schema, slot)?
                .every_member(owner, key, &mut |row| {
                    selected.exists(row)?;
                    Ok(true)
                })
                .map(drop);
        }
        // Every member is co-disclosed with this owner. As for the scalar,
        // all inputs must be visible. The deadline can be withheld separately.
        let visible = self.disclose(|rights| {
            let DisclosedLookup::Visible(at) = self.locate_in(owner, rights)? else {
                return Ok(false);
            };
            self.schema
                .observes_sources(rights, at.row(), plan.sources.iter().chain([&deadline]))
        })?;
        if visible {
            let first = |after| {
                self.selected
                    .snapshot
                    .indexes
                    .group_deadline(&self.schema, slot, owner, key, after)
            };
            if let Some(end) = first(None)? {
                self.observe_deadline(worth_value::Timestamp::from_unix_micros(end))?;
                // A past minimum bounds validity but cannot hide the next wake.
                if let Some(sample) = display.sample
                    && end <= sample.unix_micros()
                    && let Some(next) = first(Some(sample.unix_micros()))?
                {
                    self.observe_deadline(worth_value::Timestamp::from_unix_micros(next))?;
                }
            }
        }
        Ok(())
    }

    /// Compare the branch movements at the read and release fences, including ABA.
    pub fn same_movement(&self, other: &crate::commit::DbRoot) -> Result<bool, Error> {
        let a = self.root.reference(self.branch)?;
        let b = other.reference(self.branch)?;
        Ok(a.head == b.head
            && a.movement_generation == b.movement_generation
            && a.rewinds == b.rewinds)
    }

    /// A disclosed row diff alone cannot see a newly hidden contributor.
    pub fn same_group(
        &self,
        old: &Self,
        aspect: worth_id::SchemaAspectId,
        owner: EntityId,
        key: &[u8],
    ) -> Result<bool, Error> {
        let slot = self.schema.group_slot(aspect)?;
        // Memo reuse compares the disclosed answer. On a hit the recorded
        // group address samples its current deadlines again.
        Ok(self.disclosed_group(slot, aspect, owner, key)?
            == old.disclosed_group(slot, aspect, owner, key)?)
    }

    fn disclosed_group(
        &self,
        slot: usize,
        aspect: worth_id::SchemaAspectId,
        owner: EntityId,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, Error> {
        let DisclosedLookup::Visible(at) = self.locate(owner)? else {
            return Ok(None);
        };
        let plan = self.schema.reduction(aspect)?;
        let visible = if plan.reference_owner.is_some() {
            self.members_visible(self, slot, aspect, owner, key)?
        } else {
            self.disclose(|rights| {
                self.schema
                    .observes_sources(rights, at.row(), &plan.sources)
            })?
        };
        if !visible {
            return Ok(None);
        }
        Ok(Some(self.selected.snapshot.indexes.reduction(
            &self.schema,
            slot,
            owner,
            key,
        )?))
    }

    /// A watch must re-arm even when the disclosed total stays equal.
    pub(super) fn same_group_sample(
        &self,
        old: &Self,
        aspect: worth_id::SchemaAspectId,
        owner: EntityId,
        key: &[u8],
    ) -> Result<bool, Error> {
        let slot = self.schema.group_slot(aspect)?;
        let compare = |view: &Self| -> Result<Option<_>, Error> {
            let selected = Self {
                deadline_sources: None,
                ..view.for_display(self.audience.at())
            };
            let Some(bytes) = selected.disclosed_group(slot, aspect, owner, key)? else {
                return Ok(None);
            };
            selected.disclosed_group_deadlines(slot, owner, aspect, key)?;
            Ok(Some((
                bytes,
                selected.valid_until()?,
                selected.next_deadline()?,
            )))
        };
        Ok(compare(old)? == compare(self)?)
    }

    fn members_visible(
        &self,
        origin: &Self,
        position: usize,
        aspect: worth_id::SchemaAspectId,
        owner: EntityId,
        key: &[u8],
    ) -> Result<bool, Error> {
        let plan = self.schema.reduction(aspect)?;
        self.disclose_commit(&origin.selected, |rights| {
            let index = origin
                .selected
                .snapshot
                .indexes
                .reduction_index(&self.schema, position)?;
            index.every_member(owner, key, &mut |member| {
                let DisclosedLookup::Visible(at) = origin.locate_in(member, rights)? else {
                    return Ok(false);
                };
                for &source in &plan.sources {
                    if !self
                        .schema
                        .pick_disclosed(origin.rows(), rights, member, source)?
                    {
                        return Ok(false);
                    }
                }
                self.schema
                    .observes_sources(rights, at.row(), &plan.sources)
            })
        })
    }

    /// Read the originally pinned snapshot under this head's authority.
    /// A retained historical selection has no forward-line witness.
    pub fn reduction<S: WorthSummary>(
        &self,
        origin: &Self,
        position: usize,
        owner: EntityId,
        key: &[Value],
    ) -> Result<Whole<S>, Error> {
        let Some(IndexDecl::Reduction { aspect, .. }) = self.schema.indexes().get(position) else {
            return Err(Error::Schema("expected group index"));
        };
        let table = self.schema.aspect(*aspect)?.table();
        let plan = self.schema.reduction(*aspect)?;
        let class = self.schema.classes().child(table);
        if plan.reference_owner.or_else(|| class.map(|c| c.owner)) != Some(owner.table()) {
            return Err(Error::Schema("wrong group owner"));
        }
        let common = matches!((&self.access,&origin.access),(Some(a),Some(b)) if Arc::ptr_eq(a,b));
        if !crate::kernel::reduction_source(
            self.at_head(),
            common,
            std::ptr::eq(self, origin),
            self.held.is_some(),
        ) || self.branch != origin.branch
            || self.audience.as_of(origin.audience.at()) != origin.audience
        {
            return Err(Error::ForeignView);
        }
        self.require_on_branch(Ability::Enter)?;
        let DisclosedLookup::Visible(current) = self.locate(owner)? else {
            return Ok(Whole::Undisclosed);
        };
        let selected =
            self.disclose_commit(&origin.selected, |access| origin.locate_in(owner, access))?;
        let DisclosedLookup::Visible(selected) = selected else {
            return Ok(Whole::Undisclosed);
        };
        if plan.fingerprint != S::FINGERPRINT.wire_tag() || key.len() != plan.keys {
            return Err(Error::Schema("different reduction type"));
        }
        let key = crate::indexes::key_bytes(key)?;
        let allowed = if plan.reference_owner.is_some() {
            // The class edge cannot fence a move of an independent member.
            if origin.commit() != self.commit() {
                return Err(Error::SnapshotStale(origin.commit()));
            }
            self.members_visible(origin, position, *aspect, owner, &key)?
        } else {
            self.disclose_commit(&origin.selected, |rights| {
                self.schema
                    .observes_sources(rights, selected.row(), &plan.sources)
            })?
        };
        Whole::read_if(true, [allowed], || {
            let old = origin.root.reference(origin.branch)?;
            let now = self.root.reference(self.branch)?;
            // Compare grant lanes and time windows at the same relation epoch.
            // Unrelated relation churn is not evidence of a membership change.
            if origin.commit() != old.head
                || old.rewinds != now.rewinds
                || old.movement_generation > now.movement_generation
                || selected.row() != current.row()
                || selected.cluster() != current.cluster()
                || origin.posture()?
                    != posture_of(
                        &self.root,
                        self.schema.policy(),
                        self.audience,
                        &origin.head,
                    )?
            {
                return Err(Error::SnapshotStale(origin.commit()));
            }
            if old.head != now.head {
                let range = in_range(
                    owner,
                    class.ok_or(Error::SnapshotStale(origin.commit()))?.via,
                );
                if origin.rows().range_stamp(&range)? != self.rows().range_stamp(&range)? {
                    return Err(Error::SnapshotStale(origin.commit()));
                }
            }
            let bytes =
                origin
                    .selected
                    .snapshot
                    .indexes
                    .reduction(&self.schema, position, owner, &key)?;
            origin.collect_selected(std::iter::once(owner))?;
            if origin.tracks_deadlines() && self.schema.deadlines().contains_key(&table) {
                origin.group_deadline(owner, *aspect, &key)?;
                origin.record_deadline(MemoDeadline::Group(owner, *aspect, key))?;
            }
            Ok(decode_admitted(&bytes, DecodeBudget::STORED)?)
        })
    }
}
