use super::*;
use crate::facade::{
    EntityId, HomeIdentity, KmsScopeName, LocalSealedKmsProvider, PartitionId, SecretInput,
};

const CANARY: &str = "cyan frost traces a steady winter signal";

#[test]
fn sealed_payload_authenticates_every_binding_coordinate() {
    let provider = LocalSealedKmsProvider::from_master_key([4; 32]);
    let scope = KmsScopeName::new("service.credentials").unwrap();
    let binding = SecretFieldBinding {
        home: HomeIdentity::from_observed_bytes([3; 16]).unwrap(),
        entity: EntityId::new(PartitionId::new(6), 7, 8),
        aspect: "Service.Auth",
        field: "Credential",
        scope: &scope,
    };
    let input = SecretInput::new(CANARY.to_owned()).unwrap();
    let sealed = seal_secret(&provider, binding, &input.lend_to_sealer()).unwrap();
    assert!(!sealed
        .as_bytes()
        .windows(CANARY.len())
        .any(|window| window == CANARY.as_bytes()));
    assert_eq!(
        reveal_secret::<String>(&provider, binding, &sealed)
            .unwrap()
            .expose(),
        CANARY
    );
    let mut corrupted = sealed.as_bytes().to_vec();
    *corrupted.last_mut().unwrap() ^= 1;
    let corrupted = InlineBytes::try_new(corrupted).unwrap();
    assert_eq!(
        reveal_secret::<String>(&provider, binding, &corrupted).unwrap_err(),
        SecretCustodyDenial::SecretEnvelopeTampered,
    );
    assert_eq!(
        rotate_secret(&provider, binding, &corrupted, KeyVersion::new(1)).unwrap_err(),
        SecretCustodyDenial::SecretEnvelopeTampered,
    );

    let other_scope = KmsScopeName::new("service.other").unwrap();
    for wrong in [
        SecretFieldBinding {
            home: HomeIdentity::from_observed_bytes([9; 16]).unwrap(),
            ..binding
        },
        SecretFieldBinding {
            entity: EntityId::new(PartitionId::new(6), 7, 9),
            ..binding
        },
        SecretFieldBinding {
            aspect: "Service.Other",
            ..binding
        },
        SecretFieldBinding {
            field: "Other",
            ..binding
        },
        SecretFieldBinding {
            scope: &other_scope,
            ..binding
        },
    ] {
        assert_eq!(
            reveal_secret::<String>(&provider, wrong, &sealed).unwrap_err(),
            SecretCustodyDenial::SecretEnvelopeTampered,
        );
    }
}

#[test]
fn associated_data_matches_the_formal_wire_vector() {
    let scope = KmsScopeName::new("s").unwrap();
    let binding = SecretFieldBinding {
        home: HomeIdentity::from_observed_bytes([3; 16]).unwrap(),
        entity: EntityId::new(PartitionId::new(6), 7, 8),
        aspect: "A",
        field: "F",
        scope: &scope,
    };
    assert_eq!(
        binding.associated_data(KeyVersion::new(2)),
        b"worth.secret.envelope.v1\0\x03\x03\x03\x03\x03\x03\x03\x03\x03\x03\x03\x03\x03\x03\x03\x03\
          \x06\0\0\0\x07\0\0\0\0\0\0\0\x08\0\0\0\
          \x01\0\0\0\0\0\0\0A\x01\0\0\0\0\0\0\0F\x01\0\0\0\0\0\0\0s\x02\0\0\0",
    );
}

#[test]
fn rotation_preserves_the_commitment_after_the_old_key_retires() {
    let provider = LocalSealedKmsProvider::from_master_key([74; 32]);
    let scope = KmsScopeName::new("workload.token").unwrap();
    let binding = SecretFieldBinding {
        home: HomeIdentity::from_observed_bytes([31; 16]).unwrap(),
        entity: EntityId::new(PartitionId::new(1), 2, 1),
        aspect: "Workload.Spec",
        field: "Token",
        scope: &scope,
    };
    let input = SecretInput::new(CANARY.to_owned()).unwrap();
    let original = seal_secret(&provider, binding, &input.lend_to_sealer()).unwrap();
    let next = KeyVersion::new(2);
    provider.activate_version(next, [83; 32]).unwrap();
    let rotated = rotate_secret(&provider, binding, &original, next)
        .unwrap()
        .unwrap();
    provider.retire_version(KeyVersion::new(1)).unwrap();
    assert_eq!(
        reveal_secret::<String>(&provider, binding, &original).unwrap_err(),
        SecretCustodyDenial::KmsUnavailable(KmsError::KeyVersionRetired),
    );
    assert_eq!(
        reveal_secret::<String>(&provider, binding, &rotated)
            .unwrap()
            .expose(),
        CANARY
    );
    assert_eq!(
        SecretEnvelopeV1::decode(&original)
            .unwrap()
            .summary()
            .digest,
        SecretEnvelopeV1::decode(&rotated).unwrap().summary().digest,
    );
    assert!(rotate_secret(&provider, binding, &rotated, next)
        .unwrap()
        .is_none());
    for rendered in [
        format!("{input:?}"),
        input.to_string(),
        serde_json::to_string(&input).unwrap(),
    ] {
        assert!(!rendered.contains(CANARY));
    }
}
