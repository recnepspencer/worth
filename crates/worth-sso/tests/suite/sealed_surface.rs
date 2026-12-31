//! Sealed-surface compile fences for `worth-sso`.
//!
//! All 12 `compile_fail` cases run in a single check-only `trybuild::TestCases`
//! (`cargo check --bins --keep-going`) while the two positive controls verify
//! the exact public surface directly against the external `worth_sso` crate.

use worth_net::WorthNetClient;
use worth_query_decl::lowering::{Entity, Query};
use worth_query_decl::{__macro::Listing, Timestamp, WorthProgram};
use worth_query_host::KeyProvider;
use worth_query_open::{HomeConfig, RamDisk, RamMedia};
use worth_sso::{
    watermark_stream, Error, HybridSigningKey, HybridVerifyingKey, Identity, IdentityHome,
    InteropAlg, IssuedSession, KeyCustody, KeyId, RefreshTokenDigest, RefreshTokenSecret,
    RevocationWatermark, TokenClaims, TokenPolicy, UnverifiedToken, Watermark,
};
use worth_value::{SecretBinding, SecretEnvelope};

#[test]
fn keys_seeds_grants_step_ups_workloads_and_the_identity_program_offer_no_way_around_their_seals() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/classical_under_hybrid_only.rs");
    cases.compile_fail("tests/suite/ui/verify_without_policy.rs");
    cases.compile_fail("tests/suite/ui/unsealed_seeds.rs");
    cases.compile_fail("tests/suite/ui/unverified_claims.rs");
    cases.compile_fail("tests/suite/ui/forged_ring.rs");
    cases.compile_fail("tests/suite/ui/grants_stay_opaque.rs");
    cases.compile_fail("tests/suite/ui/forged_fresh_proof.rs");
    cases.compile_fail("tests/suite/ui/step_up_spent_once.rs");
    cases.compile_fail("tests/suite/ui/workload_secret_credential.rs");
    cases.compile_fail("tests/suite/ui/internal_action_projected.rs");
    cases.compile_fail("tests/suite/ui/internal_program_inferred.rs");
    cases.compile_fail("tests/suite/ui/identity_fronting_another_program.rs");
}

#[test]
fn sealed_key_token_and_refresh_doors_compile_through_the_public_surface() {
    fn open(
        provider: &dyn KeyProvider,
        binding: SecretBinding<'_>,
        sealed: &SecretEnvelope,
    ) -> Result<KeyId, Error> {
        Ok(HybridSigningKey::open(provider, binding, sealed)?.key_id())
    }

    fn read(key: &HybridVerifyingKey, token: &str, now: Timestamp) -> Result<TokenClaims, Error> {
        let policy = TokenPolicy::HybridPqOnly;
        key.verify(&UnverifiedToken::parse(token)?, policy, "home-a", now)
    }

    fn rotate(idp: &IdentityHome, wire: &str) -> Result<IssuedSession, Error> {
        let presented = RefreshTokenSecret::from_wire(wire)?;
        let _: RefreshTokenDigest = presented.digest();
        idp.rotate_refresh(&presented, "home-a")
    }

    let _ = (open, read, rotate);
    let _ = TokenPolicy::InteropAllowed(&[InteropAlg::EdDsa]);
}

#[test]
fn the_identity_program_lists_only_its_public_watermark_and_query() {
    trait Public {}
    impl Public for () {}
    impl Public for Listing<Entity, Watermark> {}
    impl Public for Listing<Query, RevocationWatermark> {}
    impl<A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P> Public
        for (A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P)
    where
        A: Public,
        B: Public,
        C: Public,
        D: Public,
        E: Public,
        F: Public,
        G: Public,
        H: Public,
        I: Public,
        J: Public,
        K: Public,
        L: Public,
        M: Public,
        N: Public,
        O: Public,
        P: Public,
    {
    }

    fn lists_only_public_types<P: WorthProgram<Declared: Public>>() {}

    fn follow(client: &mut WorthNetClient<Identity>) -> Result<(), worth_net::Error> {
        client.subscribe(watermark_stream(), None)
    }

    fn open(config: HomeConfig, custody: KeyCustody) -> Result<IdentityHome, Error> {
        let (home, _) =
            worth_query_open::HomeBuilder::<Identity>::new(RamMedia::new(&RamDisk::new()), config)
                .provide(custody.clone())
                .open()?;
        IdentityHome::open(home, custody)
    }

    lists_only_public_types::<Identity>();
    let _ = (follow, open);
}
