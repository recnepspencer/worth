//! A whole class must be visible at both endpoints before reading any measure.
use super::{posture_of, DisclosedLookup, ReadView};
use crate::derived::{Read, Target};
use crate::kernel::{follow_output, DeadlineSource};
use crate::rows::in_range;
use crate::schema::IndexDecl;
use crate::Error;
use std::sync::Arc;
use worth_authz::{Ability, FieldAccess};
use worth_id::EntityId;
use worth_value::{decode_admitted, DecodeBudget, Reduced, Value, WorthSummary};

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
                    Read::Region { region } => self.region_deadlines(region)?,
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
        let aspect = region.lane.aspect();
        let mut members = Vec::new();
        if self
            .schema
            .deadlines()
            .contains_key(&self.schema.aspect(aspect)?.table())
        {
            self.selected.snapshot.indexes.reduced(
                &self.schema,
                self.schema.group_slot(aspect)?,
                *owner,
                key,
                Some(&mut members),
            )?;
        }
        self.collect_selected(std::iter::once(*owner).chain(members))
    }

    /// Compare the branch movements at the read and release fences, including ABA.
    pub fn same_movement(&self, other: &crate::commit::DbRoot) -> Result<bool, Error> {
        let a = self.root.reference(self.branch)?;
        let b = other.reference(self.branch)?;
        Ok(a.head == b.head
            && a.movement_generation == b.movement_generation
            && a.rewinds == b.rewinds)
    }

    /// Read the originally pinned snapshot under this head's authority.
    /// A retained historical selection has no forward-line witness.
    pub fn reduced<S: WorthSummary>(
        &self,
        origin: &Self,
        position: usize,
        owner: EntityId,
        key: &[Value],
    ) -> Result<Reduced<S>, Error> {
        let Some(IndexDecl::Reduction { aspect, .. }) = self.schema.indexes().get(position) else {
            return Err(Error::Schema("expected group index"));
        };
        let table = self.schema.aspect(*aspect)?.table();
        let class = self
            .schema
            .classes()
            .child(table)
            .filter(|c| c.owner == owner.table())
            .ok_or(Error::Schema("wrong group owner"))?;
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
            return Ok(Reduced::Undisclosed);
        };
        let selected =
            self.disclose_commit(&origin.selected, |access| origin.locate_in(owner, access))?;
        let DisclosedLookup::Visible(selected) = selected else {
            return Ok(Reduced::Undisclosed);
        };
        let plan = self.schema.reduction(*aspect)?;
        if plan.fingerprint != S::FINGERPRINT.wire_tag() || key.len() != plan.keys {
            return Err(Error::Schema("different reduction type"));
        }
        let allowed = self.disclose_commit(&origin.selected, |rights| {
            for &source in &plan.sources {
                let access = rights.row(selected.row(), &self.shape(source)?)?;
                if access.field_access(0) != FieldAccess::Observed {
                    return Ok(false);
                }
            }
            Ok(true)
        })?;
        Reduced::read_if(true, [allowed], || {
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
                let range = in_range(owner, class.via);
                if origin.rows().range_stamp(&range)? != self.rows().range_stamp(&range)? {
                    return Err(Error::SnapshotStale(origin.commit()));
                }
            }
            let mut members = Vec::new();
            let track = origin.tracks_deadlines() && self.schema.deadlines().contains_key(&table);
            let bytes = origin.selected.snapshot.indexes.reduced(
                &self.schema,
                position,
                owner,
                &crate::indexes::key_bytes(key)?,
                track.then_some(&mut members),
            )?;
            origin.collect_selected(std::iter::once(owner).chain(members))?;
            Ok(decode_admitted(&bytes, DecodeBudget::STORED)?)
        })
    }
}
