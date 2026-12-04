//! The complete owned relation-integrity record grammar.
use super::super::super::wire_vocabulary::{decode_optional, write_optional};
use crate::record::application_schema::wire_vocabulary::{decode_bool, write_bool};
use crate::{
    binary_encoding::BinaryEncodingSink,
    binary_input::BinaryInput,
    denial::{
        WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
    },
    record::decode_budget::RecordDecodeAttempt,
};
mod ownership;
mod recursion;
use worth_query_declaration::facade::application_schema::{
    ApplicationRelationDeletionPolicy, ApplicationRelationIntegrityRecord,
    ApplicationRelationUniquenessScope,
};

/// Set in the deletion word of a relation whose record ends in an owned key.
const OWNED_KEY_FOLLOWS: u16 = 0x0100;
/// Set in the deletion word of a relation whose record ends in a closure
/// declaration (after any owned key).
const CLOSURE_FOLLOWS: u16 = 0x0200;

pub(super) fn write(
    output: &mut dyn BinaryEncodingSink,
    record: &ApplicationRelationIntegrityRecord,
) -> Result<(), Denial> {
    super::super::relation_graph::write_prefix(output, record.endpoints, record.cardinality)?;
    let deletion = match record.deletion {
        ApplicationRelationDeletionPolicy::RetainDanglingForAudit => 1,
        ApplicationRelationDeletionPolicy::CascadeDeleteRelations => 2,
        ApplicationRelationDeletionPolicy::RejectDeleteWithLiveRelations => 3,
        ApplicationRelationDeletionPolicy::RequireRelationDeletionInSameCommit => 4,
        ApplicationRelationDeletionPolicy::RequireRelationRetirement => 5,
        ApplicationRelationDeletionPolicy::CascadeDeleteEntities => 6,
    };
    let owned = if record.owned.is_some() { OWNED_KEY_FOLLOWS } else { 0 };
    let closure = if record.recursive.is_some() { CLOSURE_FOLLOWS } else { 0 };
    output.u16(deletion | owned | closure)?;
    write_bool(output, record.acyclic)?;
    write_bool(output, record.symmetric)?;
    write_bool(output, record.orbit)?;
    write_optional(output, record.unique.as_ref(), |output, scope| {
        output.u16(match scope {
            ApplicationRelationUniquenessScope::DirectedSemanticEdge => 1,
            ApplicationRelationUniquenessScope::NormalizedSymmetricEdge => 2,
        })
    })?;
    write_bool(output, record.same_partition_endpoints)?;
    write_optional(
        output,
        record.reaches_at_least.as_ref(),
        super::super::relation_graph::write_minimum,
    )?;
    if let Some(owned) = &record.owned {
        ownership::write(output, owned)?;
    }
    match &record.recursive {
        Some(closure) => recursion::write(output, closure),
        None => Ok(()),
    }
}

pub(super) fn decode(
    input: &mut BinaryInput<'_>,
    budget: &mut RecordDecodeAttempt,
) -> Result<ApplicationRelationIntegrityRecord, Denial> {
    let (endpoints, cardinality) = super::super::relation_graph::decode_prefix(input)?;
    let deletion = input.u16()?;
    let owned_key_follows = deletion & OWNED_KEY_FOLLOWS != 0;
    let closure_follows = deletion & CLOSURE_FOLLOWS != 0;
    let deletion = match deletion & !(OWNED_KEY_FOLLOWS | CLOSURE_FOLLOWS) {
        1 => ApplicationRelationDeletionPolicy::RetainDanglingForAudit,
        2 => ApplicationRelationDeletionPolicy::CascadeDeleteRelations,
        3 => ApplicationRelationDeletionPolicy::RejectDeleteWithLiveRelations,
        4 => ApplicationRelationDeletionPolicy::RequireRelationDeletionInSameCommit,
        5 => ApplicationRelationDeletionPolicy::RequireRelationRetirement,
        6 => ApplicationRelationDeletionPolicy::CascadeDeleteEntities,
        _ => return Err(Denial::new(Kind::UnsupportedRecordVariant)),
    };
    let acyclic = decode_bool(input)?;
    let symmetric = decode_bool(input)?;
    let orbit = decode_bool(input)?;
    let unique = decode_optional(input, decode_unique_scope)?;
    let same_partition_endpoints = decode_bool(input)?;
    let reaches_at_least = decode_optional(input, |input| {
        super::super::relation_graph::decode_minimum(input, budget)
    })?;
    let owned = match owned_key_follows {
        true => Some(ownership::decode(input)?),
        false => None,
    };
    let recursive = match closure_follows {
        true => Some(recursion::decode(input)?),
        false => None,
    };
    Ok(ApplicationRelationIntegrityRecord {
        endpoints,
        cardinality,
        deletion,
        acyclic,
        symmetric,
        orbit,
        unique,
        same_partition_endpoints,
        reaches_at_least,
        owned,
        recursive,
    })
}

fn decode_unique_scope(
    input: &mut BinaryInput<'_>,
) -> Result<ApplicationRelationUniquenessScope, Denial> {
    match input.u16()? {
        1 => Ok(ApplicationRelationUniquenessScope::DirectedSemanticEdge),
        2 => Ok(ApplicationRelationUniquenessScope::NormalizedSymmetricEdge),
        _ => Err(Denial::new(Kind::UnsupportedRecordVariant)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bytes(Vec<u8>);
    impl BinaryEncodingSink for Bytes {
        fn raw_bytes(&mut self, bytes: &[u8]) -> Result<(), Denial> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }
    }

    fn round_trip(record: &ApplicationRelationIntegrityRecord) -> (Vec<u8>, ApplicationRelationIntegrityRecord) {
        let mut bytes = Bytes(Vec::new());
        write(&mut bytes, record).unwrap();
        let mut budget = RecordDecodeAttempt::begin(
            Default::default(),
            bytes.0.len() as u64,
            crate::limits::WorthQueryPackageArchiveLimits::DEFAULT,
        )
        .unwrap();
        let decoded = decode(&mut BinaryInput::new(&bytes.0), &mut budget).unwrap();
        (bytes.0, decoded)
    }

    /// A closure declaration survives the archive; a relation without one
    /// writes exactly the bytes it wrote before closures existed.
    #[test]
    fn a_closure_declaration_round_trips_behind_its_flag() {
        use worth_query_declaration::facade::application_schema::ApplicationRelationIntegrity;
        let plain: ApplicationRelationIntegrityRecord =
            ApplicationRelationIntegrity::same_context_unbounded_retain_dangling().into();
        let closed: ApplicationRelationIntegrityRecord =
            ApplicationRelationIntegrity::same_context_unbounded_retain_dangling()
                .recursive("folder_closure", 16, 100_000)
                .into();
        let (plain_bytes, plain_decoded) = round_trip(&plain);
        let (closed_bytes, closed_decoded) = round_trip(&closed);
        assert_eq!(plain_decoded, plain);
        assert_eq!(closed_decoded, closed);
        // The encodings differ only in the deletion word's closure flag and
        // the closure trailer after the plain record.
        let flag = plain_bytes
            .iter()
            .zip(&closed_bytes)
            .position(|(plain, closed)| plain != closed)
            .expect("the closure flag differs");
        assert_eq!(closed_bytes[flag], plain_bytes[flag] | 0x02);
        assert_eq!(closed_bytes[..flag], plain_bytes[..flag]);
        assert_eq!(
            closed_bytes[flag + 1..plain_bytes.len()],
            plain_bytes[flag + 1..]
        );
        assert!(closed_bytes.len() > plain_bytes.len());
    }
    #[test]
    fn uniqueness_scope_has_only_its_two_current_discriminants() {
        for (tag, expected) in [
            (
                1_u16,
                ApplicationRelationUniquenessScope::DirectedSemanticEdge,
            ),
            (
                2,
                ApplicationRelationUniquenessScope::NormalizedSymmetricEdge,
            ),
        ] {
            assert_eq!(
                decode_unique_scope(&mut BinaryInput::new(&tag.to_be_bytes())).unwrap(),
                expected
            );
        }
        assert_eq!(
            decode_unique_scope(&mut BinaryInput::new(&9_u16.to_be_bytes()))
                .unwrap_err()
                .kind(),
            Kind::UnsupportedRecordVariant
        );
    }
    #[test]
    fn oversized_kind_count_refuses_before_allocating_or_reading_missing_names() {
        let bytes = [2_u32.to_be_bytes(), u32::MAX.to_be_bytes()].concat();
        let mut budget = RecordDecodeAttempt::begin(
            Default::default(),
            bytes.len() as u64,
            crate::limits::WorthQueryPackageArchiveLimits::DEFAULT,
        )
        .unwrap();
        assert_eq!(
            super::super::super::relation_graph::decode_minimum(
                &mut BinaryInput::new(&bytes),
                &mut budget
            )
            .unwrap_err()
            .kind(),
            Kind::NestedEntryBudgetExceeded
        );
    }
}
