//! Recorded bindings are descriptive; a changed revision never advances them.
use super::*;
use worth_foundational::facade::{ApplicationHomeBinding, HomeProgramBinding};
use worth_foundational_identities::facade::CanonicalDigestId;

fn binding(schema: u8, revision: u8) -> ApplicationHomeBinding {
    let program = HomeProgramBinding::new(
        "recorded-program".into(),
        CanonicalDigestId::new([revision; 32]),
    );
    ApplicationHomeBinding::new(
        CanonicalDigestId::new([1; 32]),
        CanonicalDigestId::new([schema; 32]),
        program.clone(),
        vec![program],
    )
    .unwrap()
}

#[test]
fn descriptor_wire_requires_v3_nonzero_domain_and_preserves_the_recorded_binding() {
    let recorded = binding(2, 3);
    let descriptor = HomeDescriptor {
        _binding_memory: None,
        identity: worth_foundational::facade::HomeIdentity::from_observed_bytes([1; 16]).unwrap(),
        incarnation: worth_foundational::facade::HomeIncarnation::initial(),
        domain: worth_foundational::facade::HomeIncarnationDomain::from_entropy([9; 32]).unwrap(),
        binding: recorded.clone(),
        build: worth_foundational::facade::ApplicationBuildIdentity::parse(
            "11111111-1111-4111-8111-111111111111",
        )
        .unwrap(),
    };
    let mut binding_bytes = Vec::new();
    crate::descriptor::binding::emit(&recorded, &mut binding_bytes);
    let mut bytes = Vec::new();
    emit(
        &descriptor,
        "runtime",
        "profile",
        &binding_bytes,
        &mut bytes,
    );
    assert!(
        matches!(admit_record(&bytes, [1; 16], "runtime", "profile", &binding_bytes).unwrap(), DescriptorBindingAdmission::Exact(recorded) if recorded.incarnation == descriptor.incarnation && recorded.domain == descriptor.domain)
    );
    let mut v2 = bytes.clone();
    v2[8..10].copy_from_slice(&2_u16.to_le_bytes());
    v2.drain(34..66);
    assert!(matches!(
        read_record(&v2, [1; 16], "runtime", "profile"),
        Err(Denial::UnsupportedVersion { observed: 2 })
    ));
    let mut zero_domain = bytes.clone();
    zero_domain[34..66].fill(0);
    assert!(matches!(
        read_record(&zero_domain, [1; 16], "runtime", "profile"),
        Err(Denial::Malformed)
    ));
    for requested in [binding(4, 3), binding(2, 5)] {
        let mut requested_bytes = Vec::new();
        crate::descriptor::binding::emit(&requested, &mut requested_bytes);
        let DescriptorBindingAdmission::TransitionRequired {
            recorded: found, ..
        } = admit_record(&bytes, [1; 16], "runtime", "profile", &requested_bytes).unwrap()
        else {
            panic!("a changed program or schema must name its transition requirement")
        };
        assert_eq!(crate::descriptor::binding::decode(found).unwrap(), recorded);
        assert_ne!(found, requested_bytes);
    }
    assert!(matches!(
        admit_record(
            &bytes,
            [1; 16],
            "another-runtime",
            "profile",
            &binding_bytes
        ),
        Err(Denial::BindingMismatch)
    ));
    assert_eq!(
        read_record(&bytes, [1; 16], "runtime", "profile")
            .unwrap()
            .incarnation
            .incarnation,
        descriptor.incarnation
    );
}
