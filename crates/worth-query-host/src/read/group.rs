//! Typed exact answers from an installed measured index.
use super::PinnedSnapshot;
use crate::schema::IndexPlan;
use crate::Error;
use std::marker::PhantomData;
use worth_query_decl::{
    Declares, EntityDecl, EntityRef, GroupIndex, IndexDecl, WorthEntity, WorthRow,
};

/// Count and signed sum in the fixed unit declared by I.
pub struct GroupTotal<I: GroupIndex> {
    count: u64,
    sum: i128,
    index: PhantomData<fn() -> I>,
}

impl<I: GroupIndex> GroupTotal<I> {
    pub fn count(&self) -> u64 {
        self.count
    }
    pub fn sum(&self) -> i128 {
        self.sum
    }
}

impl<P> PinnedSnapshot<P> {
    /// Return the entire visible class bucket, or refuse before probing it.
    pub fn group_total<I: GroupIndex>(
        &self,
        owner: EntityRef<I::Owner>,
        bucket: i64,
    ) -> Result<GroupTotal<I>, Error>
    where
        I::On: WorthEntity,
        P: Declares<I> + Declares<I::On> + Declares<I::Owner>,
    {
        let pinned = self.pinned();
        let name = I::INDEX.name();
        if I::On::ROW_NAME != I::On::ENTITY.name() || I::Owner::ROW_NAME != I::Owner::ENTITY.name()
        {
            return Err(Error::unsupported(
                name,
                "group row name differs from its declaration",
            ));
        }
        let slot = pinned
            .core
            .group_slot(&I::INDEX, &I::On::ENTITY, &I::Owner::ENTITY)?;
        let (count, sum) = pinned.group_total(slot, owner.id(), bucket, name)?;
        Ok(GroupTotal {
            count,
            sum,
            index: PhantomData,
        })
    }
}

impl crate::home::Core {
    fn group_slot(
        &self,
        index: &IndexDecl,
        on: &EntityDecl,
        owner: &EntityDecl,
    ) -> Result<usize, Error> {
        let program = &self.program;
        let name = index.name();
        let plan = self.lowered.index(name)?;
        let invalid = || Error::unsupported(name, "request differs from the installed group index");
        let IndexPlan::GroupSum {
            owner: class,
            logical,
            slot,
            ..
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
        Ok(slot)
    }
}
