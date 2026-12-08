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
