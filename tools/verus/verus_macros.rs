//! The one bridge between Verus and `cargo`: each production body is written
//! once, proved by Verus and compiled unchanged by `cargo`.
//!
//! Every Verus-bearing kernel mounts this file with
//! `#[macro_use] #[path = ".../tools/verus/verus_macros.rs"] mod verus_macros;`.
//! Under `cfg(verus_keep_ghost)` (set only by the verifier) the macros keep
//! `requires`/`ensures`, loop invariants and proof blocks; plain builds erase
//! them. `tools/verus/run_verus.py` follows the `#[path]` into this file and
//! audits it with the kernel.
#![allow(unused_macros, reason = "each kernel uses only the macros it needs")]

#[cfg(verus_keep_ghost)]
macro_rules! verus_fn {
    (
        $(#[$meta:meta])*
        $vis:vis const fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        verus! {
            $(#[$meta])*
            $vis const fn $name ( $($args)* ) -> ($res: $ret)
                ensures $($ens)*
            {
                $($body)*
            }
        }
    };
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
        $vis:vis const fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        $(#[$meta])*
        $vis const fn $name ( $($args)* ) -> $ret {
            $($body)*
        }
    };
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

/// Ghost variables only the verifier sees, in scope for the rest of the body.
#[cfg(verus_keep_ghost)]
macro_rules! ghost_decl {
    ($($tt:tt)*) => {
        proof_decl! { $($tt)* }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! ghost_decl {
    ($($tt:tt)*) => {};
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

/// A method of `impl $owner` with its proof-only contract.
#[cfg(verus_keep_ghost)]
macro_rules! verus_method {
    (
        impl $owner:ident;
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        $(ensures { $($ens:tt)* })?
        body $body:block
    ) => {
        verus! {
            impl $owner {
                $(#[$fn_meta])*
                $vis fn $name ( $($args)* ) -> ($res: $ret)
                    $(requires $($req)*)?
                    $(ensures $($ens)*)?
                $body
            }
        }
    };
    (
        impl $owner:ident;
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        $(ensures { $($ens:tt)* })?
        body_with_ok_proof { $($stmts:tt)* }
        ok_proof { $($pf:tt)* }
        ok_value { $ok:expr }
    ) => {
        verus! {
            impl $owner {
                $(#[$fn_meta])*
                $vis fn $name ( $($args)* ) -> ($res: $ret)
                    $(requires $($req)*)?
                    $(ensures $($ens)*)?
                {
                    $($stmts)*
                    proof { $($pf)* }
                    $ok
                }
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! verus_method {
    (
        impl $owner:ident;
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        $(ensures { $($ens:tt)* })?
        body $body:block
    ) => {
        impl $owner {
            $(#[$fn_meta])*
            $vis fn $name ( $($args)* ) -> $ret
            $body
        }
    };
    (
        impl $owner:ident;
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        $(ensures { $($ens:tt)* })?
        body_with_ok_proof { $($stmts:tt)* }
        ok_proof { $($pf:tt)* }
        ok_value { $ok:expr }
    ) => {
        impl $owner {
            $(#[$fn_meta])*
            $vis fn $name ( $($args)* ) -> $ret {
                $($stmts)*
                $ok
            }
        }
    };
}

/// A scanning method of `impl $owner` with its loop invariant and measure.
#[cfg(verus_keep_ghost)]
macro_rules! verus_scan_method {
    (
        impl $owner:ident;
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(ensures { $($ens:tt)* })?
        init { $($init:tt)* }
        while ($cond:expr)
        invariant { $($inv:tt)* }
        decreases { $($dec:tt)* }
        step $step:block
        after { $($after:tt)* }
    ) => {
        verus! {
            impl $owner {
                $(#[$fn_meta])*
                $vis fn $name ( $($args)* ) -> ($res: $ret)
                    $(ensures $($ens)*)?
                {
                    $($init)*
                    while $cond
                        invariant $($inv)*
                        decreases $($dec)*
                    $step
                    $($after)*
                }
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! verus_scan_method {
    (
        impl $owner:ident;
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(ensures { $($ens:tt)* })?
        init { $($init:tt)* }
        while ($cond:expr)
        invariant { $($inv:tt)* }
        decreases { $($dec:tt)* }
        step $step:block
        after { $($after:tt)* }
    ) => {
        impl $owner {
            $(#[$fn_meta])*
            $vis fn $name ( $($args)* ) -> $ret {
                $($init)*
                while $cond
                $step
                $($after)*
            }
        }
    };
}
