//! The membership cut is made once per closed population. Only the
//! committed count and the final count decide incarnation continuity.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

// A prior absence at planning time cannot authorize a later overwrite.
verus_fn! {
    pub(crate) fn admit_group_birth(occupied: bool) -> (admitted: bool);
    ensures {
        admitted <==> !occupied,
    }
    body {
        !occupied
    }
}

verus_fn! {
    pub(crate) fn group_ready(writers: bool, donors: bool) -> (ready: bool);
    ensures {
        ready <==> !writers && !donors,
    }
    body {
        !writers && !donors
    }
}

verus_fn! {
    pub(crate) fn group_move(old: bool, new: bool, equal: bool) -> (touch: (bool, bool));
    ensures {
        touch.0 <==> old && !equal,
        touch.1 <==> new && !equal,
        old && new && !equal ==> touch == (true, true),
        equal ==> touch == (false, false),
    }
    body {
        (old && !equal, new && !equal)
    }
}

verus_fn! {
    pub(crate) fn group_step(prior: u64, removed: u64, added: u64) -> (step: Option<(u64, bool, bool)>);
    ensures {
        step.is_some() <==> removed <= prior && prior - removed + added <= u64::MAX,
        step matches Some((count, birth, retire)) ==> (
            count == prior - removed + added
            && (birth <==> prior == 0 && count > 0)
            && (retire <==> prior > 0 && count == 0)
            && (prior > 0 && added > 0 ==> !birth && !retire)
        ),
    }
    body {
        if removed > prior {
            return None;
        }
        let kept = prior - removed;
        if added > u64::MAX - kept {
            return None;
        }
        let count = kept + added;
        Some((count, prior == 0 && count > 0, prior > 0 && count == 0))
    }
}
