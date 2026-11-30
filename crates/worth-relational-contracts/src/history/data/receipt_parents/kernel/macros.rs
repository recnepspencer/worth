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

#[cfg(verus_keep_ghost)]
macro_rules! receipt_parents_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        verus! {
            impl ReceiptParents {
                $(#[$fn_meta])*
                $vis fn $name ( $($args)* ) -> ($res: $ret)
                    ensures $($ens)*
                {
                    $($body)*
                }
            }
        }
    };
}

#[cfg(not(verus_keep_ghost))]
macro_rules! receipt_parents_fn {
    (
        $(#[$fn_meta:meta])*
        $vis:vis fn $name:ident ( $($args:tt)* ) -> ($res:ident : $ret:ty);
        ensures { $($ens:tt)* }
        body { $($body:tt)* }
    ) => {
        impl ReceiptParents {
            $(#[$fn_meta])*
            $vis fn $name ( $($args)* ) -> $ret {
                $($body)*
            }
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
