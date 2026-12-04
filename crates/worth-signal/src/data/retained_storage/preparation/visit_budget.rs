//! Arithmetic admission for each step of a bounded Signal traversal.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

macro_rules! visit_admission {
    ($wrapper:ident) => {
        $wrapper! {
            pub enum VisitAdmission {
                Next(usize),
                Overflow,
                Exhausted(usize),
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! runtime_items {
    ($($item:item)*) => { $($item)* };
}

#[cfg(not(verus_keep_ghost))]
visit_admission!(runtime_items);
#[cfg(verus_keep_ghost)]
visit_admission!(verus);

macro_rules! advance_visits {
    ($prior:expr, $count:expr, $limit:expr) => {
        match $prior.checked_add($count) {
            None => VisitAdmission::Overflow,
            Some(next) => match $limit {
                Some(limit) if next > limit => VisitAdmission::Exhausted(limit),
                _ => VisitAdmission::Next(next),
            },
        }
    };
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn advance(prior: usize, count: usize, limit: Option<usize>) -> VisitAdmission {
    advance_visits!(prior, count, limit)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub fn advance(prior: usize, count: usize, limit: Option<usize>)
        -> (admission: VisitAdmission)
        ensures
            admission is Overflow <==> prior as int + count as int > usize::MAX as int,
            admission is Exhausted ==> {
                let maximum = admission->Exhausted_0;
                limit == Some(maximum) && prior as int + count as int > maximum as int
            },
            admission is Next ==> {
                let next = admission->Next_0;
                next as int == prior as int + count as int
                   && match limit {
                        Some(maximum) => next <= maximum
                            && (count > 0 ==> maximum - (next as int) < maximum - (prior as int)),
                        None => true,
                    }
            },
    {
        advance_visits!(prior, count, limit)
    }
}
