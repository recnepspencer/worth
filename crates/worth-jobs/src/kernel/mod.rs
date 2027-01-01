//! Executable decisions shared by packed custody and admission.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[macro_use]
#[path = "../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_fn! {
    pub(crate) fn pack_fits(bytes: u64, ceiling: u64, count: u32) -> (ok: bool);
    ensures { ok <==> 0 < count <= 256 && bytes <= ceiling && bytes <= 67108864, }
    body {
        count > 0 && count <= 256 && bytes <= ceiling && bytes <= 67_108_864
    }
}

verus_fn! {
    /// The directory is contiguous. Addition cannot wrap, even on malformed input.
    pub(crate) fn unpack(at: u64, offset: u64, size: u64, part_limit: u64, remaining: u64)
        -> (end: Option<u64>);
    ensures {
        end.is_some() <==> offset == at && 0 < size <= part_limit && size <= 4194304
            && size <= remaining && at + size <= u64::MAX,
        end matches Some(n) ==> n == at + size,
    }
    body {
        if offset == at && size != 0 && size <= part_limit && size <= 4_194_304 && size <= remaining {
            at.checked_add(size)
        } else {
            None
        }
    }
}

verus_loop_fn! {
    /// Validate the sorted union of the packs against the promised coordinates.
    pub(crate) fn merge_coordinates(expected: &[u64], actual: &[u64]) -> (ok: bool);
    ensures {
        ok <==> expected@.len() == actual@.len() &&
            (forall|i: int| 0 <= i < actual@.len() ==> actual@[i] == expected@[i]
                && (i > 0 ==> actual@[i-1] < actual@[i])),
    }
    init {
        if expected.len() != actual.len() { return false; }
        let mut i: usize = 0;
        let mut last: u64 = 0;
    }
    while (i < actual.len())
    invariant {
        i <= actual@.len(), expected@.len() == actual@.len(),
        i > 0 ==> last == actual@[i-1],
        forall|j: int| 0 <= j < i ==> actual@[j] == expected@[j]
            && (j > 0 ==> actual@[j-1] < actual@[j]),
    }
    decreases { actual@.len() - i }
    step {
        let Some(&key) = actual.get(i) else { return false; };
        if expected.get(i) != Some(&key) || (i > 0 && last >= key) {
            verified! { assert(actual@[i as int] != expected@[i as int]
                || (i > 0 && actual@[i-1] >= actual@[i as int])); }
            return false;
        }
        last = key;
        i += 1;
    }
    after { true }
}

verus_fn! {
    /// Only the entire manifest can become visible, and only once every
    /// member matches its entry.
    pub(crate) fn visible(promised: usize, attached: usize, exact: bool) -> (ok: bool);
    ensures { ok <==> exact && promised > 0 && attached == promised, }
    body {
        exact && promised != 0 && attached == promised
    }
}

verus_fn! {
    pub(crate) fn rely(standing: bool, required: usize, verified: usize) -> (ok: bool);
    ensures { ok <==> standing && required > 0 && verified == required, }
    body { standing && required != 0 && verified == required }
}

verus_fn! {
    /// Reserve across packs, including uploads still in flight. Logical
    /// totals count repeated content even when the store deduplicates it.
    pub(crate) fn reserve(used: u64, more: u64, ceiling: u64) -> (total: Option<u64>);
    ensures {
        total.is_some() <==> used + more <= ceiling,
        total matches Some(n) ==> n == used + more,
    }
    body {
        match used.checked_add(more) {
            Some(n) if n <= ceiling => Some(n),
            _ => None,
        }
    }
}

verus_fn! {
    /// An answer that comes in parts is asked for only under family limits,
    /// without which its value could land alone.
    pub(crate) fn parts_limited(parts: bool, limited: bool) -> (ok: bool);
    ensures { ok <==> (parts ==> limited), }
    body { !parts || limited }
}

verus_fn! {
    /// An ordinary completion cannot stand in for packed publication.
    pub(crate) fn completion_mode(signed: bool, packed: bool, supplied: bool) -> (ok: bool);
    ensures { ok <==> signed && (packed <==> supplied), }
    body { signed && packed == supplied }
}

verus_fn! {
    /// A historical read or release is disjoint from current reliance.
    /// Disclosure is sampled through the same pin before and after IO.
    pub(crate) fn access(disclosed: bool, valid: bool, active: bool, historical: bool) -> (ok: bool);
    ensures { ok <==> disclosed && valid && (if historical { !active } else { active }), }
    body { disclosed && valid && active != historical }
}

verus_fn! {
    /// A disclosed occurrence must still match its manifest and attachment.
    pub(crate) fn member(owner: bool, key: bool, digest: bool, size: u64, expected: u64) -> (ok: bool);
    ensures { ok <==> owner && key && digest && 0 < size <= 4194304 && size == expected, }
    body { owner && key && digest && size != 0 && size <= 4_194_304 && size == expected }
}

verus_fn! {
    /// An attempt spends its complete, nonempty upload set or nothing.
    pub(crate) fn bound_uploads(supplied: usize, held: usize) -> (ok: bool);
    ensures { ok <==> 0 < held && supplied == held, }
    body { held != 0 && supplied == held }
}

verus_fn! {
    /// An approval rule protects every intake only when no publication
    /// can skip it or satisfy it without a voter.
    pub(crate) fn mandatory_vote(always: bool, bypassable: bool, needs_vote: bool) -> (required: bool);
    ensures {
        required <==> always && !bypassable && needs_vote,
    }
    body { always && needs_vote && !bypassable }
}

verus_fn! {
    pub(crate) fn quarantine_quorum(required: bool, distinct: bool, mandatory: bool) -> (admit: bool);
    ensures {
        required ==> (admit <==> distinct || mandatory),
        !required ==> admit,
    }
    body { !required || distinct || mandatory }
}

verus_fn! {
    /// Queueing and reissue spend the same absolute budget.
    pub(crate) fn attempt_end(now: i64, runtime_end: i64, deadline: Option<i64>) -> (end: Option<i64>);
    ensures {
        end.is_none() <==> (deadline matches Some(d) && now >= d),
        end matches Some(e) ==> e <= runtime_end
            && (deadline matches Some(d) ==> e <= d)
            && (e == runtime_end || deadline == Some(e)),
    }
    body {
        match deadline {
            Some(d) if now >= d => None,
            Some(d) if d < runtime_end => Some(d),
            _ => Some(runtime_end),
        }
    }
}

verus_fn! {
    /// Issue holds only the current instant. Renewal keeps time already granted.
    pub(crate) fn lease_end(held: i64, asked: i64, end: i64) -> (until: i64);
    ensures {
        until >= held,
        held <= end ==> until <= end,
        until == held || until == (if asked < end { asked } else { end }),
        until >= (if asked < end { asked } else { end }),
    }
    body {
        let capped = if asked < end { asked } else { end };
        if held > capped { held } else { capped }
    }
}
