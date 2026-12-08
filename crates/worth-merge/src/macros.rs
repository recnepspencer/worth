//! Macros that let plain `cargo` compile the exact bodies Verus proves.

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

/// One production body, proved by the verifier and compiled by plain `cargo`.
#[cfg(verus_keep_ghost)]
macro_rules! merge_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        verus! {
            $(#[$fn_meta])*
            $vis fn $name ( $($args)* ) -> ($res: $ret)
                $(requires $($req)*)?
                ensures $($ens)*
            {
                $($body)*
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! merge_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        $(#[$fn_meta])*
        $vis fn $name ( $($args)* ) -> $ret {
            $($body)*
        }
    };
}

/// A production loop with its proof-only invariant and termination measure.
#[cfg(verus_keep_ghost)]
macro_rules! merge_loop_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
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
            $(#[$fn_meta])*
            $vis fn $name ( $($args)* ) -> ($res: $ret)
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
macro_rules! merge_loop_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        init { $($init:tt)* }
        while ($cond:expr)
        invariant { $($inv:tt)* }
        decreases { $($dec:tt)* }
        step $step:block
        after { $($after:tt)* }
    ) => {
        $(#[$fn_meta])*
        $vis fn $name ( $($args)* ) -> $ret {
            $($init)*
            while $cond
            $step
            $($after)*
        }
    };
}

/// One generic production body, proved by the verifier and compiled by plain `cargo`.
#[cfg(verus_keep_ghost)]
macro_rules! dag_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident [ $($generics:tt)* ] ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        verus! {
            $(#[$fn_meta])*
            $vis fn $name $($generics)* ( $($args)* ) -> ($res: $ret)
                $(requires $($req)*)?
                ensures $($ens)*
            {
                $($body)*
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! dag_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident [ $($generics:tt)* ] ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        $(#[$fn_meta])*
        $vis fn $name $($generics)* ( $($args)* ) -> $ret {
            $($body)*
        }
    };
}

/// A generic production loop with its proof-only invariant and termination measure.
#[cfg(verus_keep_ghost)]
macro_rules! dag_loop_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident [ $($generics:tt)* ] ( $($args:tt)* ) -> ($res:ident : $ret:ty);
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
            $(#[$fn_meta])*
            $vis fn $name $($generics)* ( $($args)* ) -> ($res: $ret)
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
macro_rules! dag_loop_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident [ $($generics:tt)* ] ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        $(requires { $($req:tt)* })?
        ensures { $($ens:tt)* }
        init { $($init:tt)* }
        while ($cond:expr)
        invariant { $($inv:tt)* }
        decreases { $($dec:tt)* }
        step $step:block
        after { $($after:tt)* }
    ) => {
        $(#[$fn_meta])*
        $vis fn $name $($generics)* ( $($args)* ) -> $ret {
            $($init)*
            while $cond
            $step
            $($after)*
        }
    };
}

/// Statements only the verifier sees; plain `cargo` compiles them away.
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
