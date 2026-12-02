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
macro_rules! kernel_fn {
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
macro_rules! kernel_fn {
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
