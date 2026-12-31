//! The conformance vectors of the `SsoSoundness` Lean models
//! (`proofs/lean/SsoSoundness`), parsed from the proofs themselves and
//! compared with what production computes. The Lean kernel proves each
//! model produces its vector; these tests prove production does too.
use super::{fixture::*, sso_world::*};
use aws_lc_rs::digest::{digest, SHA256};
use worth_http::StepUpChallenge;
use worth_query_decl::{PurposeId, ScopeKey};
use worth_query_host::{GrantTarget, IntentDigest};
use worth_sso::step_up_challenge;

pub const HYBRID_SIG: &str = include_str!("../../../../proofs/lean/SsoSoundness/HybridSig.lean");
const PURPOSE: &str = include_str!("../../../../proofs/lean/SsoSoundness/PurposeAttenuation.lean");
const STEP_UP: &str = include_str!("../../../../proofs/lean/SsoSoundness/StepUpSoundness.lean");
const REFUSALS: &str =
    include_str!("../../../../proofs/lean/SsoSoundness/AuthNonInterference.lean");

/// The bytes of `def <name> : Array UInt8 := #[..]` in a Lean source.
pub fn lean_vector(source: &str, name: &str) -> Test<Vec<u8>> {
    let start = format!("def {name} : Array UInt8 :=");
    let (_, rest) = source.split_once(&start).ok_or("no such vector")?;
    let (_, list) = rest.split_once("#[").ok_or("no array literal")?;
    let (list, _) = list.split_once(']').ok_or("unterminated array literal")?;
    Ok(list
        .split(',')
        .map(|byte| byte.trim().parse())
        .collect::<Result<_, _>>()?)
}

#[test]
fn a_purpose_admits_what_the_lean_model_admits() -> Test {
    let purposes = [None, Some(PurposeId::new(1)), Some(PurposeId::new(2))];
    let table: Vec<u8> = purposes
        .iter()
        .flat_map(|&bound| {
            purposes
                .iter()
                .map(move |&acting| u8::from(PurposeId::admits(bound, acting)))
        })
        .collect();
    assert_eq!(table, lean_vector(PURPOSE, "admitsVector")?);
    Ok(())
}

#[test]
fn the_step_up_challenge_hashes_the_lean_preimage() -> Test {
    let preimage = lean_vector(STEP_UP, "stepUpVector")?;
    let coverage = [GrantTarget::Scope(ScopeKey::__from_raw_storage(7))];
    assert_eq!(
        StepUpChallenge::canonical_coverage(&coverage),
        [1, 7, 0, 0, 0, 0, 0, 0, 0]
    );
    let challenge = step_up_challenge(
        &subject(2).principal_key(),
        &IntentDigest::new([9; 32]),
        &coverage,
        &[3; 32],
    );
    assert_eq!(digest(&SHA256, &preimage).as_ref(), challenge);
    Ok(())
}

/// A response as the Lean model's `wire` lays it out.
fn wire(reply: &Reply) -> Vec<u8> {
    [&reply.status.to_be_bytes()[..], &reply.body].concat()
}

#[test]
fn each_route_class_refuses_with_the_lean_models_response() -> Test {
    let w = World::open()?;
    let auth = w.post("/auth/passkey/login/finish", None, b"not an assertion")?;
    assert_eq!(wire(&auth), lean_vector(REFUSALS, "authRefusalVector")?);
    let token = w.form("/oauth/token", "grant_type=authorization_code&code=unknown")?;
    assert_eq!(wire(&token), lean_vector(REFUSALS, "tokenRefusalVector")?);
    let request = w.get("/oauth/authorize?client_id=stranger", None)?;
    assert_eq!(
        wire(&request),
        lean_vector(REFUSALS, "requestRefusalVector")?
    );
    Ok(())
}
