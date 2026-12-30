//! None means more than u64::MAX members. The only admitted sums are
//! reachable by that many signed i64 leaves, including after decoding.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(verus_keep_ghost)]
#[macro_use]
#[path = "../../../../../tools/verus/verus_macros.rs"]
mod verus_macros;

verus_items! {
    pub type Total = Option<(u64, i128)>;
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn valid(t: Total) -> bool {
        match t {
            None => true,
            Some((n, s)) => n as int * (i64::MIN as int) <= s as int <= n as int * (i64::MAX as int),
        }
    }

    pub open spec fn plus(a: Total, b: Total) -> Total {
        match (a, b) {
            (Some((m, x)), Some((n, y))) if m as int + n as int <= u64::MAX as int =>
                Some(((m + n) as u64, (x + y) as i128)),
            _ => None,
        }
    }

    pub proof fn exact(a: Total, b: Total)
        requires valid(a), valid(b),
        ensures
            valid(plus(a, b)),
            match (a,b) {
                (Some((m,x)), Some((n,y))) if m as int + n as int <= u64::MAX as int =>
                    plus(a,b) is Some && plus(a,b)->Some_0.0 as int == m as int + n as int
                        && plus(a,b)->Some_0.1 as int == x as int + y as int,
                _ => plus(a,b) is None,
            },
    {}

    pub proof fn associative(a: Total, b: Total, c: Total)
        requires valid(a), valid(b), valid(c),
        ensures plus(plus(a,b), c) == plus(a, plus(b,c)),
    {
        exact(a,b);
        exact(b,c);
        exact(plus(a,b),c);
        exact(a,plus(b,c));
    }

    pub proof fn identity(a: Total)
        ensures plus(Some((0,0)),a) == a, plus(a,Some((0,0))) == a,
    {}
}

verus_fn! {
    pub fn empty() -> (result: Total);
    ensures { valid(result), result == Some((0,0)), }
    body { Some((0,0)) }
}

verus_fn! {
    pub fn leaf(amount: i64) -> (result: Total);
    ensures { valid(result), result == Some((1,amount as i128)), }
    body { Some((1, i128::from(amount))) }
}

verus_fn! {
    pub fn admitted(n: u64, s: i128) -> (ok: bool);
    ensures { ok == valid(Some((n,s))), }
    body {
        let count = i128::from(n);
        count * i128::from(i64::MIN) <= s && s <= count * i128::from(i64::MAX)
    }
}

verus_fn! {
    pub fn combine(a: Total, b: Total) -> (result: Total);
    requires { valid(a), valid(b), }
    ensures { result == plus(a,b), valid(result), }
    body {
        match (a,b) {
            (Some((m,x)), Some((n,y))) if m <= u64::MAX - n => {
                Some((m + n, x + y))
            }
            _ => None,
        }
    }
}

verus_fn! {
    pub fn open_reduction(owner: bool, fields: bool) -> (open: bool);
    ensures { open == (owner && fields), !fields ==> !open, !owner ==> !open, }
    body { owner && fields }
}
