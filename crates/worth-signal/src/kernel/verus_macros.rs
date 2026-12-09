//! One production body, proved by Verus and compiled unchanged by `cargo`.
//!
//! Under `cfg(verus_keep_ghost)` (set only by the verifier) the macros keep
//! `requires`/`ensures` and proof blocks; plain builds erase them.

#[cfg(verus_keep_ghost)]
macro_rules! verus_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident $(< $($gen:ident : $bound:path),+ >)? ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        verus! {
            $(#[$meta])*
            $vis fn $name $(< $($gen : $bound),+ >)? ( $($args)* ) -> ($res: $ret)
                $(requires $($req)*)?
                ensures $($ens)*
            {
                $($body)*
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! verus_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident $(< $($gen:ident : $bound:path),+ >)? ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        $(#[$meta])*
        $vis fn $name $(< $($gen : $bound),+ >)? ( $($args)* ) -> $ret {
            $($body)*
        }
    };
}

/// Statements only the verifier sees.
#[cfg(verus_keep_ghost)]
macro_rules! verified {
    ($($tt:tt)*) => {
        proof! { $($tt)* }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! verified {
    ($($tt:tt)*) => {};
}

/// Items the verifier must see (types, constants) with no proof content.
#[cfg(verus_keep_ghost)]
macro_rules! verus_items {
    ($($tt:tt)*) => {
        verus! { $($tt)* }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! verus_items {
    ($($tt:tt)*) => {
        $($tt)*
    };
}

/// A production loop with its proof-only invariant and termination measure.
#[cfg(verus_keep_ghost)]
macro_rules! verus_loop_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident $(< $($gen:ident : $bound:path),+ >)? ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        init { $($init:tt)* }
        while ($cond:expr)
        invariant { $($inv:tt)* }
        decreases { $($dec:tt)* }
        step $step:block
        after { $($after:tt)* }
    ) => {
        verus! {
            $(#[$meta])*
            $vis fn $name $(< $($gen : $bound),+ >)? ( $($args)* ) -> ($res: $ret)
                $(requires $($req)*)?
                ensures $($ens)*
            {
                $($init)*
                while $cond
                    invariant $($inv)*
                    decreases $($dec)*
                $step
                $($after)*
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! verus_loop_fn {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident $(< $($gen:ident : $bound:path),+ >)? ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        init { $($init:tt)* }
        while ($cond:expr)
        invariant { $($inv:tt)* }
        decreases { $($dec:tt)* }
        step $step:block
        after { $($after:tt)* }
    ) => {
        $(#[$meta])*
        $vis fn $name $(< $($gen : $bound),+ >)? ( $($args)* ) -> $ret {
            $($init)*
            while $cond
            $step
            $($after)*
        }
    };
}
