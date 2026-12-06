use super::*;

/// The v1 digest of `fields()` with the single security basis `[5; 32]`,
/// fixed before the canonical-basis preparation left the write path.
const V1_GOLDEN: &str = "150043ebf5c10d8d0fba65839c8cfde0772e6d842b7536766cc02848afe42b62";

fn fields() -> StorePhysicalMutationRequestCanonicalFields {
    StorePhysicalMutationRequestCanonicalFields {
        store: [1; 16],
        durability_policy: [2; 32],
        scope_family: 1,
        scope_identity: [3; 32],
        payload: [4; 32],
        durability_request: 1,
        operation_family: 1,
    }
}

fn basis(byte: u8) -> PhysicalMutationSecurityBasis {
    PhysicalMutationSecurityBasis::from_admitted_security([byte; 32])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn v1_golden_vector_changes_every_effect_relevant_field() {
    let fields = fields();
    let base = fingerprint_bytes(fields, &[basis(5)]);
    assert_eq!(hex(&base), V1_GOLDEN);
    for changed_fields in [
        StorePhysicalMutationRequestCanonicalFields {
            store: [9; 16],
            ..fields
        },
        StorePhysicalMutationRequestCanonicalFields {
            durability_policy: [9; 32],
            ..fields
        },
        StorePhysicalMutationRequestCanonicalFields {
            scope_family: 9,
            ..fields
        },
        StorePhysicalMutationRequestCanonicalFields {
            scope_identity: [9; 32],
            ..fields
        },
        StorePhysicalMutationRequestCanonicalFields {
            payload: [9; 32],
            ..fields
        },
        StorePhysicalMutationRequestCanonicalFields {
            durability_request: 9,
            ..fields
        },
        StorePhysicalMutationRequestCanonicalFields {
            operation_family: 9,
            ..fields
        },
    ] {
        assert_ne!(base, fingerprint_bytes(changed_fields, &[basis(5)]));
    }
    assert_ne!(base, fingerprint_bytes(fields, &[basis(9)]));
}

/// Deriving needs an admitted durability policy identity, which only a
/// recovery-runtime owner build can mint.
#[cfg(feature = "recovery-runtime-owner")]
mod derived {
    use std::hint::black_box;

    use sha2::{Digest, Sha256};
    use worth_store_physical_format::store_namespace::{
        ProposedStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
    };

    use super::super::allocation_probe::{allocated_bytes_during, alone_in_its_process};
    use super::*;

    /// The request whose canonical fields are `fields()`.
    fn input(
        security_bases: &[PhysicalMutationSecurityBasis],
    ) -> PhysicalMutationFingerprintInput<'_> {
        let proposed =
            ProposedStoreIdentity::from_nonzero_bytes([1; 16]).expect("nonzero identity");
        PhysicalMutationFingerprintInput {
            store: StoreNamespaceIdentityRecord::new(StoreNamespaceVersion::CURRENT, proposed)
                .published_identity(),
            durability_policy: PhysicalDurabilityPolicyIdentity::from_recovery_binding([2; 32]),
            scope: PhysicalMutationRequestScope::record_append([3; 32]),
            payload: PhysicalMutationPayloadDigest::from_validated_payload([4; 32]),
            durability_request: PhysicalMutationDurabilityRequest::StoreCommitDurability,
            operation_family: PhysicalMutationOperationFamily::RecordAppend,
            security_bases,
        }
    }

    /// An encoder written from the v1 layout alone: length-prefixed fields, then
    /// the basis count and each basis in ascending order.
    fn independent_v1(sorted_bases: &[[u8; 32]]) -> [u8; 32] {
        let mut digest = Sha256::new();
        let mut field = |bytes: &[u8]| {
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
        };
        field(b"store.physical.mutation.request-fingerprint.v1");
        field(&[1; 16]);
        field(&[2; 32]);
        field(&[1]);
        field(&[3; 32]);
        field(&[4; 32]);
        field(&[1]);
        field(&[1]);
        field(&(sorted_bases.len() as u32).to_le_bytes());
        for basis in sorted_bases {
            field(basis);
        }
        digest.finalize().into()
    }

    #[test]
    fn derived_request_keeps_the_v1_golden_digest_and_exact_native_basis() {
        let derived = PhysicalMutationRequestFingerprint::derive(input(&[basis(5)])).unwrap();

        assert_eq!(hex(&derived.bytes()), V1_GOLDEN);
        assert_eq!(derived.bytes(), independent_v1(&[[5; 32]]));
        assert_eq!(
            derived.equivalence_basis(),
            StoreDigestEquivalenceBasis::exact_native_basis(
                StoreCanonicalBasisFamily::PhysicalMutationRequestFingerprint,
            )
            .identity()
        );
        assert_eq!(derived, reopen_exact_native_fingerprint(derived.bytes()));
    }

    #[test]
    fn security_bases_hash_in_canonical_order_whatever_order_they_arrive_in() {
        let expected = independent_v1(&[[5; 32], [6; 32], [9; 32]]);
        for arrival in [[5, 6, 9], [9, 5, 6], [6, 9, 5], [9, 6, 5]] {
            let bases = arrival.map(basis);
            let derived = PhysicalMutationRequestFingerprint::derive(input(&bases)).unwrap();
            assert_eq!(derived.bytes(), expected, "arrival order {arrival:?}");
        }
    }

    #[test]
    fn missing_or_duplicate_security_bases_are_denied() {
        use PhysicalMutationFingerprintDenial::{DuplicateSecurityBasis, MissingSecurityBasis};
        let derive = |bases: &[PhysicalMutationSecurityBasis]| {
            PhysicalMutationRequestFingerprint::derive(input(bases))
        };

        assert_eq!(derive(&[]), Err(MissingSecurityBasis));
        assert_eq!(derive(&[basis(5), basis(5)]), Err(DuplicateSecurityBasis));
        assert_eq!(
            derive(&[basis(9), basis(5), basis(9)]),
            Err(DuplicateSecurityBasis)
        );
        assert_eq!(
            derive(&[basis(5), basis(6), basis(6)]),
            Err(DuplicateSecurityBasis)
        );
    }

    #[test]
    fn canonical_security_bases_derive_without_heap_allocation() {
        if !alone_in_its_process(
            module_path!(),
            "canonical_security_bases_derive_without_heap_allocation",
        ) {
            return;
        }
        let single = [basis(5)];
        let several = [basis(5), basis(6), basis(9)];
        let reordered = [basis(9), basis(5), basis(6)];
        let canonical_inputs = [input(&single), input(&several)];
        let reordered_input = input(&reordered);

        let canonical_bytes = allocated_bytes_during(|| {
            for request in canonical_inputs {
                black_box(PhysicalMutationRequestFingerprint::derive(black_box(request)).unwrap());
            }
        });
        let reordered_bytes = allocated_bytes_during(|| {
            black_box(
                PhysicalMutationRequestFingerprint::derive(black_box(reordered_input)).unwrap(),
            );
        });

        assert_eq!(canonical_bytes, 0, "a canonical request allocated");
        // The probe is live: only the out-of-order request needs a sorted copy.
        assert_eq!(reordered_bytes, std::mem::size_of_val(&reordered));
    }
}
