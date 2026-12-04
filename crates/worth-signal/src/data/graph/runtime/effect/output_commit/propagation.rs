//! A stable output settles waiters without discovering new subscribers.
#![allow(unexpected_cfgs)]

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

macro_rules! propagation {
    ($delta:expr, $deferred:expr) => {
        match $delta {
            Some(delta) => OutputPropagation::Changed(delta),
            None if $deferred => OutputPropagation::Deferred,
            None => OutputPropagation::Stable,
        }
    };
}

#[cfg(not(verus_keep_ghost))]
pub(super) enum OutputPropagation<T> {
    Changed(T),
    Deferred,
    Stable,
}

#[cfg(not(verus_keep_ghost))]
pub(super) fn output_propagation<T>(delta: Option<T>, deferred: bool) -> OutputPropagation<T> {
    propagation!(delta, deferred)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub enum OutputPropagation<T> {
        Changed(T),
        Deferred,
        Stable,
    }

    pub fn output_propagation<T>(delta: Option<T>, deferred: bool)
        -> (route: OutputPropagation<T>)
        ensures
            route is Changed <==> delta.is_some(),
            route is Changed ==> route->Changed_0 == delta.unwrap(),
            route is Deferred <==> delta.is_none() && deferred,
            route is Stable <==> delta.is_none() && !deferred,
    {
        propagation!(delta, deferred)
    }
}
