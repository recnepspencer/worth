//! Typed exact answers from an installed measured index.
use super::PinnedSnapshot;
use crate::schema::IndexPlan;
use crate::Error;
use std::marker::PhantomData;
use worth_query_decl::{Declares, Entity, EntityRef, GroupIndex, Index, WorthEntity, WorthRow};

/// Count and signed sum in the fixed unit declared by I.
pub struct GroupTotal<I: GroupIndex> {
    count: u64,
    sum: i128,
    index: PhantomData<fn() -> I>,
}

impl<I: GroupIndex> GroupTotal<I> {
    pub(crate) fn new(count: u64, sum: i128) -> Self {
        Self {
            count,
            sum,
            index: PhantomData,
        }
    }

    pub fn count(&self) -> u64 {
        self.count
    }
    pub fn sum(&self) -> i128 {
        self.sum
    }
}

impl<P> PinnedSnapshot<P> {
    /// Return the entire visible class bucket, or refuse before probing it.
    #[inline]
    pub fn group_total<I: GroupIndex>(
        &self,
        owner: EntityRef<I::Owner>,
        bucket: i64,
    ) -> Result<GroupTotal<I>, Error>
    where
        I::On: WorthEntity,
        P: Declares<Index, I> + Declares<Entity, I::On> + Declares<Entity, I::Owner>,
    {
        self.inner.group_total::<I>(owner, bucket)
    }
}

impl crate::read::PinnedCore {
    pub(super) fn group_total<I: GroupIndex>(
        &self,
        owner: EntityRef<I::Owner>,
        bucket: i64,
    ) -> Result<GroupTotal<I>, Error>
    where
        I::On: WorthEntity,
    {
        let pinned = self.pinned()?;
        let (slot, _) = pinned.core.group_slot::<I>()?;
        let (count, sum) = pinned.group_total(slot, owner.id(), bucket, I::INDEX.name())?;
        Ok(GroupTotal::new(count, sum))
    }
}

impl crate::home::Core {
    pub(crate) fn group_slot<I: GroupIndex>(
        &self,
    ) -> Result<(usize, worth_id::SchemaAspectId), Error>
    where
        I::On: WorthEntity,
    {
        let (index, on, owner) = (&I::INDEX, &I::On::ENTITY, &I::Owner::ENTITY);
        let name = I::INDEX.name();
        if I::On::ROW_NAME != I::On::ENTITY.name() || I::Owner::ROW_NAME != I::Owner::ENTITY.name()
        {
            return Err(Error::unsupported(
                name,
                "group row name differs from its declaration",
            ));
        }
        let program = &self.program;
        let plan = self.lowered.index(name)?;
        let invalid = || Error::unsupported(name, "request differs from the installed group index");
        let IndexPlan::GroupSum {
            owner: class,
            logical,
            slot,
            aspect,
        } = plan.plan
        else {
            return Err(invalid());
        };
        if program.indexes().get(logical) != Some(index)
            || index.on() != on.name()
            || plan.table != on.table()
            || class != owner.table()
            || program.entity(owner.name()) != Some(owner)
            || program.entity(on.name()) != Some(on)
        {
            return Err(invalid());
        }
        Ok((slot, aspect))
    }
}
