use crate::allocation_observation::{live_bytes, peak};
use crate::aspects::{
    AspectKey, AspectMask, CanonicalFieldPath, FieldKey, FoundationalAllocationKind,
    FoundationalAllocationObservation, FoundationalAllocationVisitor, MutationMask,
    PortableAspectContractBasis, PortableAspectFieldSet, PortableAspectPatchOperation,
    PortableRecordAspectPatch, StructAspectValue,
};
use crate::facade::{AspectContractRevision, AspectIdentity, StoredValueText};
use crate::values::{AspectValue, InlineBytes, InternedString};
use proptest::prelude::*;

// These fixtures give each holder distinct backing, so no duplication
// allowance is needed when comparing with the allocator's physical extent.
const MAX_EXACT_SLACK: usize = 0;

#[derive(Default)]
struct Observed(usize);

impl FoundationalAllocationVisitor for Observed {
    fn visit(&mut self, allocation: FoundationalAllocationObservation) -> bool {
        self.0 = self.0.checked_add(allocation.bytes as usize).unwrap();
        true
    }
}

fn retained<T>(build: impl FnOnce() -> T) -> (T, usize) {
    peak(|| {
        let value = build();
        (value, live_bytes())
    })
    .0
}

fn bounded(quote: usize, actual: usize) -> Result<(), TestCaseError> {
    prop_assert!(quote >= actual, "quote {quote}, actual {actual}");
    prop_assert!(
        quote <= actual + MAX_EXACT_SLACK,
        "quote {quote}, actual {actual}"
    );
    Ok(())
}

fn backing(length: usize, spare: usize, ch: char) -> String {
    let mut text = String::with_capacity(length + spare);
    text.extend(std::iter::repeat_n(ch, length));
    text
}

fn field(length: usize, ch: char) -> FieldKey {
    FieldKey::new(backing(length.max(1), 0, ch)).unwrap()
}

fn scalar(length: usize, spare: usize, kind: u8) -> AspectValue {
    match kind {
        0 => AspectValue::String(InternedString::Raw(backing(length, spare, 's'))),
        1 => AspectValue::String(InternedString::Stored(StoredValueText::new(backing(
            length, spare, 's',
        )))),
        _ => {
            let mut bytes = Vec::with_capacity(length + spare);
            bytes.resize(length, 7);
            AspectValue::InlineBytes(InlineBytes::try_new(bytes).unwrap())
        }
    }
}

fn lengths() -> impl Strategy<Value = usize> {
    prop_oneof![
        Just(0),
        Just(1),
        Just(7),
        Just(8),
        Just(15),
        Just(16),
        Just(24),
        Just(32),
        Just(8193),
        0usize..8194
    ]
}

fn basis(length: usize) -> PortableAspectContractBasis {
    PortableAspectContractBasis::new(
        AspectKey::new(backing(length.max(1), 0, 'a')).unwrap(),
        AspectIdentity(1),
        AspectContractRevision(1),
    )
}

fn compare_key_and_value(length: usize, spare: usize, kind: u8) -> Result<(), TestCaseError> {
    let (field, bytes) = retained(|| field(length, 'f'));
    let mut observed = Observed::default();
    field.visit_allocations(
        true,
        None,
        FoundationalAllocationKind::ValueBacking,
        &mut observed,
    );
    bounded(field.owned_retained_bytes(), bytes)?;
    bounded(observed.0, bytes)?;

    let (basis, bytes) = retained(|| basis(length));
    let mut observed = Observed::default();
    basis.key().visit_allocations(
        true,
        None,
        FoundationalAllocationKind::SchemaContract,
        &mut observed,
    );
    bounded(basis.owned_retained_bytes(), bytes)?;
    bounded(observed.0, bytes)?;

    let (value, bytes) = retained(|| scalar(length, spare, kind));
    let mut observed = Observed::default();
    value.visit_allocations(true, None, &mut observed);
    bounded(value.owned_retained_bytes(), bytes)?;
    bounded(observed.0, bytes)
}

#[test]
fn allocator_layout_matches_at_each_alignment_boundary() {
    for length in [0, 1, 7, 8, 15, 16, 24, 32, 8193] {
        for kind in 0..3 {
            compare_key_and_value(length, 17, kind).unwrap();
        }
    }
}

proptest! {
    #[test]
    fn keys_and_values_quote_the_backing_visited_by_the_allocator(
        length in lengths(), spare in 0usize..64, kind in 0u8..3,
    ) {
        compare_key_and_value(length, spare, kind)?;
    }

    #[test]
    fn paths_and_masks_quote_their_owned_rosters(length in lengths(), nested in any::<bool>()) {
        let path = || {
            if nested {
                CanonicalFieldPath::new([field(length, 'a'), field(length, 'b')]).unwrap()
            } else {
                CanonicalFieldPath::single(field(length, 'a'))
            }
        };
        let (single, bytes) = retained(path);
        bounded(single.owned_retained_bytes(), bytes)?;

        let (mask, bytes) = retained(|| AspectMask::<MutationMask>::new([path()]));
        bounded(mask.owned_retained_bytes(), bytes)?;
    }

    #[test]
    fn portable_patch_quotes_allocated_keys_payloads_and_vector_capacity(
        length in lengths(), spare in 0usize..64, kind in 0u8..3,
    ) {
        let (operation, bytes) = retained(|| PortableAspectPatchOperation::PatchFields {
            basis: basis(length),
            selected_fields: vec![field(length, 'a'), field(length, 'b')],
            field_sets: vec![PortableAspectFieldSet::new(field(length, 'a'), scalar(length, spare, kind))],
            field_clears: vec![field(length, 'b')],
        });
        bounded(operation.owned_retained_bytes(), bytes)?;

        let (patch, bytes) = retained(|| {
            let mut operations = Vec::with_capacity(5);
            operations.push(PortableAspectPatchOperation::SetWhole {
                basis: basis(length),
                value: scalar(length, spare, kind).into(),
            });
            operations.push(PortableAspectPatchOperation::ClearWhole { basis: basis(length) });
            PortableRecordAspectPatch::new(operations)
        });
        bounded(patch.owned_retained_bytes(), bytes)?;
    }

    #[test]
    fn structured_values_quote_their_persistent_fields(
        length in lengths(), spare in 0usize..64, kind in 0u8..3,
    ) {
        let (structure, bytes) = retained(|| StructAspectValue::new([
            (field(length, 'a'), scalar(length, spare, kind)),
            (field(length, 'b'), scalar(length, spare, kind)),
        ]).unwrap());
        let mut observed = Observed::default();
        structure.visit_allocations(true, &mut observed);
        bounded(structure.owned_retained_bytes(), bytes)?;
        bounded(observed.0, bytes)?;
    }
}
