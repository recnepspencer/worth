//! A declaration carries a scope exactly when its isolation is scoped, in one
//! canonical order, and any other bytes are refused.
use super::{decode_manifest, encode_manifest, manifest_len, Input};
use crate::application_home::home_forks::{HomeForkDenial, HomeForkForker, HomeForkManifest};
use worth_foundational::facade::{
    EnvironmentIsolation, ForkEffectScope, ForkPrincipalPolicy, HomeIncarnationDomain,
    OutboundPosture,
};

fn manifest(isolation: EnvironmentIsolation, effects: &[&str]) -> HomeForkManifest {
    HomeForkManifest {
        name: "preview".into(),
        domain: HomeIncarnationDomain::from_entropy([7; 32]).unwrap(),
        isolation,
        effects: effects.iter().copied().collect::<ForkEffectScope>(),
        principals: ForkPrincipalPolicy::InheritProdPrincipals,
        branch: "environment-preview".into(),
        parent: None,
        forker: HomeForkForker::new("issuer".into(), "subject".into()),
        clock_unix_nanos: None,
        lease_ends_unix_nanos: Some(9),
    }
}

fn encoded(manifest: &HomeForkManifest) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode_manifest(manifest, &mut bytes);
    assert_eq!(bytes.len(), manifest_len(manifest));
    bytes
}

fn decoded(bytes: &[u8]) -> Result<HomeForkManifest, HomeForkDenial> {
    let mut input = Input(bytes);
    let manifest = decode_manifest(&mut input)?;
    match input.0.is_empty() {
        true => Ok(manifest),
        false => Err(HomeForkDenial::Malformed),
    }
}

/// Swap the first occurrence of `from` in `bytes` for `to`, of equal length.
fn replaced(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let at = bytes
        .windows(from.len())
        .position(|window| window == from)
        .expect("the encoded classes are present");
    let mut out = bytes.to_vec();
    out[at..at + to.len()].copy_from_slice(to);
    out
}

#[test]
fn a_scoped_declaration_keeps_its_classes_in_canonical_order() {
    let scoped = manifest(
        EnvironmentIsolation::live().scoped(),
        &["b-notice", "a-notice"],
    );
    let back = decoded(&encoded(&scoped)).unwrap();
    assert_eq!(back, scoped);
    assert_eq!(
        back.effects.classes().collect::<Vec<_>>(),
        ["a-notice", "b-notice"]
    );
    assert_eq!(back.isolation.outbound(), OutboundPosture::Scoped);
}

#[test]
fn an_unscoped_declaration_records_no_scope_section() {
    for isolation in [
        EnvironmentIsolation::live(),
        EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
        EnvironmentIsolation::sandboxed(OutboundPosture::LiveOutboundOverride),
    ] {
        let plain = manifest(isolation, &[]);
        let scoped = manifest(isolation.scoped(), &[]);
        assert_eq!(encoded(&scoped).len(), encoded(&plain).len() + 4);
        assert_eq!(decoded(&encoded(&plain)).unwrap(), plain);
    }
}

#[test]
fn classes_out_of_order_twice_or_on_an_unscoped_tag_are_refused() {
    let bytes = encoded(&manifest(
        EnvironmentIsolation::live().scoped(),
        &["a", "b"],
    ));
    let class = |name: u8| [1, 0, 0, 0, name];
    let pair = |first: u8, second: u8| [class(first), class(second)].concat();
    let reordered = replaced(&bytes, &pair(b'a', b'b'), &pair(b'b', b'a'));
    assert!(matches!(
        decoded(&reordered),
        Err(HomeForkDenial::Malformed)
    ));
    let repeated = replaced(&bytes, &pair(b'a', b'b'), &pair(b'a', b'a'));
    assert!(matches!(decoded(&repeated), Err(HomeForkDenial::Malformed)));
    // The same bytes under the unscoped live tag leave the scope unread.
    let tag = 4 * 4 + "preview".len() + "environment-preview".len() + 6 + 7 + 32;
    let mut unscoped = bytes.clone();
    assert_eq!(unscoped[tag], 4);
    unscoped[tag] = 0;
    assert!(matches!(decoded(&unscoped), Err(HomeForkDenial::Malformed)));
    unscoped[tag] = 6;
    assert!(matches!(decoded(&unscoped), Err(HomeForkDenial::Malformed)));
}

#[test]
fn only_a_scoped_isolation_may_name_classes() {
    let refused = manifest(EnvironmentIsolation::live(), &["a-notice"]);
    assert!(matches!(refused.validate(), Err(HomeForkDenial::Malformed)));
    let empty = manifest(EnvironmentIsolation::live().scoped(), &[""]);
    assert!(matches!(empty.validate(), Err(HomeForkDenial::NameEmpty)));
    let long = "x".repeat(257);
    let oversized = manifest(EnvironmentIsolation::live().scoped(), &[long.as_str()]);
    assert!(matches!(
        oversized.validate(),
        Err(HomeForkDenial::NameTooLong)
    ));
    assert!(
        manifest(EnvironmentIsolation::live().scoped(), &["a-notice"])
            .validate()
            .is_ok()
    );
}
