//! Observed-remove membership of one set member.

use crate::Error;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Where one add of a member is live. `tag` ranks the add's identity.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    // v2-guard: plain-data
    pub struct TagPresence {
        pub tag: u64,
        pub base: bool,
        pub target: bool,
        pub source: bool,
    }

    /// What an add and a remove that did not see each other mean.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ConcurrentRule {
        Conflict,
        AddWins,
        RemoveWins,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum MemberOutcome {
        /// The add tags that stay live. The member is visible iff there is one.
        Live(Vec<u64>),
        ConcurrentAddRemove,
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    impl TagPresence {
        /// Only the target made this add since the base.
        pub open spec fn added_by_target(self) -> bool {
            self.target && !self.base && !self.source
        }

        pub open spec fn added_by_source(self) -> bool {
            self.source && !self.base && !self.target
        }

        /// The target consumed an add it had seen.
        pub open spec fn removed_by_target(self) -> bool { self.base && !self.target }

        pub open spec fn removed_by_source(self) -> bool { self.base && !self.source }

        /// `(T ∩ S) ∪ (T \ B) ∪ (S \ B)`.
        pub open spec fn kept(self) -> bool {
            (self.target && self.source) || (self.target && !self.base)
                || (self.source && !self.base)
        }

        /// Kept, unless it raced a remove that wins.
        pub open spec fn survives(self, drop_target: bool, drop_source: bool) -> bool {
            self.kept() && !(drop_target && self.added_by_target())
                && !(drop_source && self.added_by_source())
        }
    }

    pub open spec fn any(tags: Seq<TagPresence>, holds: spec_fn(TagPresence) -> bool) -> bool {
        exists|i: int| #![trigger tags[i]] 0 <= i < tags.len() && holds(tags[i])
    }

    /// The target added while the source removed.
    pub open spec fn target_add_raced(tags: Seq<TagPresence>) -> bool {
        any(tags, |p: TagPresence| p.added_by_target())
            && any(tags, |p: TagPresence| p.removed_by_source())
    }

    pub open spec fn source_add_raced(tags: Seq<TagPresence>) -> bool {
        any(tags, |p: TagPresence| p.added_by_source())
            && any(tags, |p: TagPresence| p.removed_by_target())
    }

    pub open spec fn surviving(
        tags: Seq<TagPresence>, drop_target: bool, drop_source: bool,
    ) -> Seq<u64>
        decreases tags.len(),
    {
        if tags.len() == 0 {
            Seq::empty()
        } else if tags.last().survives(drop_target, drop_source) {
            surviving(tags.drop_last(), drop_target, drop_source).push(tags.last().tag)
        } else {
            surviving(tags.drop_last(), drop_target, drop_source)
        }
    }

    /// The whole meaning of one member's merge.
    pub open spec fn member_result(
        tags: Seq<TagPresence>, rule: ConcurrentRule,
    ) -> Option<Seq<u64>> {
        let (t, s) = (target_add_raced(tags), source_add_raced(tags));
        match rule {
            ConcurrentRule::Conflict => if t || s { None } else {
                Some(surviving(tags, false, false))
            },
            ConcurrentRule::AddWins => Some(surviving(tags, false, false)),
            ConcurrentRule::RemoveWins => Some(surviving(tags, t, s)),
        }
    }
}

verus_items! {
    /// What one pass over a member's tags sees.
    #[derive(Clone, Copy)]
    struct Races {
        target_adds: bool,
        source_adds: bool,
        target_removes: bool,
        source_removes: bool,
    }
}

merge_loop_fn! {
    fn races(tags: &Vec<TagPresence>) -> (races: Races);
    ensures {
        races.target_adds == any(tags@, |p: TagPresence| p.added_by_target()),
        races.source_adds == any(tags@, |p: TagPresence| p.added_by_source()),
        races.target_removes == any(tags@, |p: TagPresence| p.removed_by_target()),
        races.source_removes == any(tags@, |p: TagPresence| p.removed_by_source()),
    }
    init {
        let mut races = Races {
            target_adds: false, source_adds: false, target_removes: false, source_removes: false,
        };
        let mut index: usize = 0;
    }
    while (index < tags.len())
    invariant {
        index <= tags@.len(),
        races.target_adds == any(tags@.take(index as int), |p: TagPresence| p.added_by_target()),
        races.source_adds == any(tags@.take(index as int), |p: TagPresence| p.added_by_source()),
        races.target_removes
            == any(tags@.take(index as int), |p: TagPresence| p.removed_by_target()),
        races.source_removes
            == any(tags@.take(index as int), |p: TagPresence| p.removed_by_source()),
    }
    decreases { tags@.len() - index }
    step {
        if let Some(&p) = tags.get(index) {
            verified! {
                lemma_any_grows(tags@, index as int, |p: TagPresence| p.added_by_target());
                lemma_any_grows(tags@, index as int, |p: TagPresence| p.added_by_source());
                lemma_any_grows(tags@, index as int, |p: TagPresence| p.removed_by_target());
                lemma_any_grows(tags@, index as int, |p: TagPresence| p.removed_by_source());
            }
            races = Races {
                target_adds: races.target_adds || (p.target && !p.base && !p.source),
                source_adds: races.source_adds || (p.source && !p.base && !p.target),
                target_removes: races.target_removes || (p.base && !p.target),
                source_removes: races.source_removes || (p.base && !p.source),
            };
        }
        index += 1;
    }
    after {
        verified! { assert(tags@.take(index as int) =~= tags@); }
        races
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    proof fn lemma_any_grows(
        tags: Seq<TagPresence>, at: int, holds: spec_fn(TagPresence) -> bool,
    )
        requires 0 <= at < tags.len(),
        ensures
            any(tags.take(at + 1), holds) == (any(tags.take(at), holds) || holds(tags[at])),
    {
        let (short, long) = (tags.take(at), tags.take(at + 1));
        if any(short, holds) {
            let i = choose|i: int| #![trigger short[i]] 0 <= i < short.len() && holds(short[i]);
            assert(long[i] == short[i]);
        }
        if holds(tags[at]) { assert(long[at] == tags[at]); }
        if any(long, holds) {
            let i = choose|i: int| #![trigger long[i]] 0 <= i < long.len() && holds(long[i]);
            if i < at { assert(short[i] == long[i]); }
        }
    }
}

merge_loop_fn! {
    fn survivors(tags: &Vec<TagPresence>, drop_target: bool, drop_source: bool)
        -> (live: Vec<u64>);
    ensures { live@ == surviving(tags@, drop_target, drop_source), }
    init {
        let mut live: Vec<u64> = Vec::new();
        let mut index: usize = 0;
        verified! {
            assert(tags@.take(0) =~= Seq::<TagPresence>::empty());
            assert(live@ =~= Seq::<u64>::empty());
        }
    }
    while (index < tags.len())
    invariant {
        index <= tags@.len(),
        live@ == surviving(tags@.take(index as int), drop_target, drop_source),
    }
    decreases { tags@.len() - index }
    step {
        if let Some(&p) = tags.get(index) {
            verified! {
                let next = tags@.take(index as int + 1);
                assert(next.drop_last() =~= tags@.take(index as int));
                assert(next.last() == p);
            }
            let added_by_target = p.target && !p.base && !p.source;
            let added_by_source = p.source && !p.base && !p.target;
            let kept = (p.target && p.source) || (p.target && !p.base) || (p.source && !p.base);
            if kept && !(drop_target && added_by_target) && !(drop_source && added_by_source) {
                live.push(p.tag);
            }
        }
        index += 1;
    }
    after {
        verified! { assert(tags@.take(index as int) =~= tags@); }
        live
    }
}

merge_fn! {
    /// Merge one member. A remove consumes only the adds it saw, so a causal
    /// re-add stands and an independent add keeps its own tag.
    ///
    /// Complexity: O(tags either side touched).
    pub fn reconcile_member(tags: &Vec<TagPresence>, rule: ConcurrentRule)
        -> (outcome: MemberOutcome);
    ensures {
        match outcome {
            MemberOutcome::Live(live) => member_result(tags@, rule) == Some(live@),
            MemberOutcome::ConcurrentAddRemove => member_result(tags@, rule) is None,
        },
    }
    body {
        let seen = races(tags);
        let target_raced = seen.target_adds && seen.source_removes;
        let source_raced = seen.source_adds && seen.target_removes;
        match rule {
            ConcurrentRule::Conflict => {
                if target_raced || source_raced {
                    MemberOutcome::ConcurrentAddRemove
                } else {
                    MemberOutcome::Live(survivors(tags, false, false))
                }
            }
            ConcurrentRule::AddWins => MemberOutcome::Live(survivors(tags, false, false)),
            ConcurrentRule::RemoveWins => {
                MemberOutcome::Live(survivors(tags, target_raced, source_raced))
            }
        }
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn keeps_every_add(tags: Seq<TagPresence>) -> bool {
        forall|i: int| #![trigger tags[i]] 0 <= i < tags.len() ==>
            !tags[i].removed_by_target() && !tags[i].removed_by_source()
    }

    pub open spec fn every_live_tag(tags: Seq<TagPresence>) -> Seq<u64>
        decreases tags.len(),
    {
        if tags.len() == 0 {
            Seq::empty()
        } else if tags.last().target || tags.last().source {
            every_live_tag(tags.drop_last()).push(tags.last().tag)
        } else {
            every_live_tag(tags.drop_last())
        }
    }
}

merge_loop_fn! {
    /// Admit a set that only grows, or name an add one side removed.
    pub fn admit_union_only(tags: &Vec<TagPresence>)
        -> (admitted: Result<Vec<u64>, Error>);
    ensures {
        match admitted {
            Ok(live) => keeps_every_add(tags@) && live@ == every_live_tag(tags@),
            Err(_) => !keeps_every_add(tags@),
        },
    }
    init {
        let mut live: Vec<u64> = Vec::new();
        let mut index: usize = 0;
        verified! {
            assert(tags@.take(0) =~= Seq::<TagPresence>::empty());
            assert(live@ =~= Seq::<u64>::empty());
        }
    }
    while (index < tags.len())
    invariant {
        index <= tags@.len(),
        live@ == every_live_tag(tags@.take(index as int)),
        forall|i: int| #![trigger tags@[i]] 0 <= i < index ==>
            !tags@[i].removed_by_target() && !tags@[i].removed_by_source(),
    }
    decreases { tags@.len() - index }
    step {
        if let Some(&p) = tags.get(index) {
            verified! {
                let next = tags@.take(index as int + 1);
                assert(next.drop_last() =~= tags@.take(index as int));
                assert(next.last() == p);
            }
            if p.base && (!p.target || !p.source) {
                verified! {
                    assert(tags@[index as int].removed_by_target()
                        || tags@[index as int].removed_by_source());
                }
                return Err(Error::UnionOnlyRemoval { tag: p.tag });
            }
            if p.target || p.source {
                live.push(p.tag);
            }
        }
        index += 1;
    }
    after {
        verified! { assert(tags@.take(index as int) =~= tags@); }
        Ok(live)
    }
}
