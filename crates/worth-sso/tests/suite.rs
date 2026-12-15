#![forbid(unsafe_code)]

/// Asserts `$result` is a refusal matching `$refusal`, naming `$context`
/// when it is not.
macro_rules! assert_refused {
    ($result:expr, $refusal:pat $(if $guard:expr)? $(, $context:expr)?) => {
        match $result {
            Err($refusal) $(if $guard)? => {}
            other => panic!(
                "expected {}, got {:?}{}",
                stringify!($refusal),
                other,
                String::new() $(+ &format!(" at {:?}", $context))?
            ),
        }
    };
}

mod suite {
    mod admission;
    mod algorithms;
    mod auth_codes;
    mod custody;
    mod durability;
    mod fixture;
    mod front_door;
    mod refresh;
    mod restore;
    mod rotation;
    mod sealed_surface;
    mod sign_out;
    mod signatures;
    mod token_lifecycle_trace;
}
