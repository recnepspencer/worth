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
    mod cohosted_approvals;
    mod custody;
    mod durability;
    mod enterprise;
    mod enterprise_world;
    mod federated_standing;
    mod federation;
    mod federation_trace;
    mod fixture;
    mod formal_vectors;
    mod front_door;
    mod group_sync;
    mod inbound_oidc;
    mod isolated_identity;
    mod mock_idp;
    mod oidc_client;
    mod oidc_flow;
    mod oidc_registration;
    mod oidc_requests;
    mod one_time_codes;
    mod passkey_device;
    mod passkeys;
    mod provider_keys;
    mod refresh;
    mod refusals;
    mod restore;
    mod rotation;
    mod scale_and_recovery;
    mod scim;
    mod sealed_surface;
    mod sign_out;
    mod signatures;
    mod sso_messages;
    mod sso_world;
    mod standing_batches;
    mod standing_catch_up;
    mod standing_handles;
    mod standing_races;
    mod standing_reactivation;
    mod step_up;
    mod token_lifecycle_trace;
    mod watermark_cutoff;
    mod workload_mtls;
    mod workloads;
}
