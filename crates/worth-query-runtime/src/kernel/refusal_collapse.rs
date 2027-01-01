//! The external refusal decision. T is the entire proposed wire payload,
//! including its class, declared name and text. None has one encoding.
//! The caller supplies the ruling for this reader, never a visibility bit
//! from the request. For producers it comes from the commit's author check.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[derive(Clone, Copy)]
    pub enum Cause<T> {
        Indeterminate,
        Input(T),
        Missing(T),
        Withheld(T),
        Producer(T),
        Rows(T),
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn observable<T>(cause: Cause<T>, reader: bool) -> bool {
        match cause {
            Cause::Input(_) | Cause::Indeterminate => true,
            Cause::Missing(_) | Cause::Withheld(_) => false,
            Cause::Producer(_) | Cause::Rows(_) => reader,
        }
    }

    pub open spec fn payload<T>(cause: Cause<T>, unknown: T) -> T {
        match cause {
            Cause::Indeterminate => unknown,
            Cause::Input(t) | Cause::Missing(t) | Cause::Withheld(t)
                | Cause::Producer(t) | Cause::Rows(t) => t,
        }
    }

    pub open spec fn external<T>(cause: Cause<T>, reader: bool, unknown: T) -> Option<T> {
        if observable(cause, reader) { Some(payload(cause, unknown)) } else { None }
    }

    // Worlds may even differ in the reason visibility failed. If an
    // observable refusal exists, only its disclosed payload must agree.
    pub proof fn collapse_total_and_s8_noninterfering<T>(
        a: Cause<T>, b: Cause<T>, sees_a: bool, sees_b: bool, unknown: T,
    )
        ensures
            observable(a, sees_a) ==> external(a, sees_a, unknown) == Some(payload(a, unknown)),
            !observable(a, sees_a) ==> external(a, sees_a, unknown) == None::<T>,
            observable(a, sees_a) == observable(b, sees_b)
                && (observable(a, sees_a) ==> payload(a, unknown) == payload(b, unknown))
                ==> external(a, sees_a, unknown) == external(b, sees_b, unknown),
    {}
}

verus_fn! {
    pub fn collapse<T: Copy>(cause: Cause<T>, reader: bool, unknown: T) -> (wire: Option<T>);
    ensures {
        wire == external(cause, reader, unknown),
    }
    body {
        match cause {
            Cause::Indeterminate => Some(unknown),
            Cause::Input(detail) => Some(detail),
            Cause::Missing(_) => None,
            Cause::Withheld(_) => None,
            Cause::Producer(domain) => if reader { Some(domain) } else { None },
            Cause::Rows(detail) => if reader { Some(detail) } else { None },
        }
    }
}
