//! A whole class must be visible at both endpoints before reading any measure.
use super::{posture_of, DisclosedLookup, ReadView};
use crate::rows::in_range;
use crate::schema::IndexDecl;
use crate::Error;
use std::sync::Arc;
use worth_authz::Ability;
use worth_id::EntityId;

impl ReadView {
    /// Compare the branch movements at the read and release fences, including ABA.
    pub fn same_movement(&self, other: &Self) -> Result<bool, Error> {
        let a = self.root.reference(self.branch)?;
        let b = other.root.reference(other.branch)?;
        Ok(self.branch == other.branch
            && a.head == b.head
            && a.movement_generation == b.movement_generation
            && a.rewinds == b.rewinds)
    }

    /// Read the originally pinned snapshot under this head's authority.
    /// A retained historical selection has no forward-line witness.
    pub fn group_total(
        &self,
        origin: &Self,
        position: usize,
        owner: EntityId,
        bucket: i64,
    ) -> Result<(u64, i128), Error> {
        let Some(IndexDecl::GroupSum { aspect, .. }) = self.schema.indexes().get(position) else {
            return Err(Error::Schema("expected group index"));
        };
        let table = self.schema.aspect(*aspect)?.table();
        let class = self
            .schema
            .classes()
            .child(table)
            .filter(|c| c.owner == owner.table())
            .ok_or(Error::Schema("wrong group owner"))?;
        if !matches!((&self.access,&origin.access),(Some(a),Some(b)) if Arc::ptr_eq(a,b))
            || self.branch != origin.branch
            || self.commit() != self.head.id
            || self.audience.as_of(origin.audience.at()) != origin.audience
        {
            return Err(Error::ForeignView);
        }
        self.require_on_branch(Ability::Enter)?;
        let DisclosedLookup::Visible(current) = self.locate(owner)? else {
            return Err(Error::UnknownEntity(owner));
        };
        let selected =
            self.disclose_commit(&origin.selected, |access| origin.locate_in(owner, access))?;
        let DisclosedLookup::Visible(selected) = selected else {
            return Err(Error::UnknownEntity(owner));
        };
        let old = origin.root.reference(origin.branch)?;
        let now = self.root.reference(self.branch)?;
        // Compare grant lanes and time windows at the same relation epoch.
        // Unrelated relation churn is not evidence of a membership change.
        if (!origin.is_candidate() && origin.commit() != old.head)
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
        origin
            .selected
            .snapshot
            .indexes
            .group_total(&self.schema, position, (owner, bucket))
    }
}
