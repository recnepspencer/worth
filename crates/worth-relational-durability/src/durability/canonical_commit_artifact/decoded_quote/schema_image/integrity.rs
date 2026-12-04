//! Full relation-integrity declarations retain IDs, kind rosters and source names.
use super::*;
use worth_relational_contracts::internal_port::identity::data::primitives::KindId;
use worth_relational_contracts::internal_port::schema::data::*;

pub(super) fn quote(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut total = OwnerAllocation::default();
    value.fields(request, |name, raw| {
        let bytes = match name {
            "endpoint_kind_contracts" => {
                vector::<EndpointKindContractDeclaration>(raw, request, |row| {
                    declaration(row, request)
                })?
            }
            "cardinality_contracts" => {
                vector::<CardinalityContractDeclaration>(raw, request, |row| {
                    declaration(row, request)
                })?
            }
            "uniqueness_contracts" => {
                vector::<UniquenessContractDeclaration>(raw, request, |row| {
                    declaration(row, request)
                })?
            }
            "symmetry_contracts" => vector::<SymmetryContractDeclaration>(raw, request, |row| {
                declaration(row, request)
            })?,
            "endpoint_deletion_integrity_contracts" => {
                vector::<EndpointDeletionIntegrityDeclaration>(raw, request, |row| {
                    declaration(row, request)
                })?
            }
            "acyclicity_contracts" => {
                vector::<AcyclicityContractDeclaration>(raw, request, |row| {
                    declaration(row, request)
                })?
            }
            "partition_isolation_contracts" => {
                vector::<PartitionIsolationContractDeclaration>(raw, request, |row| {
                    declaration(row, request)
                })?
            }
            "connectivity_minimum_contracts" => {
                vector::<ConnectivityMinimumContractDeclaration>(raw, request, |row| {
                    declaration(row, request)
                })?
            }
            "aggregate_identity" => optional(raw, |row| aggregate(row, request))?,
            "current_publication_storage" => {
                optional(raw, |row| current_publication_storage(row, request))?
            }
            "plan_revision" => OwnerAllocation::default(),
            _ => return Err(malformed()),
        };
        add(&mut total, bytes)
    })?;
    Ok(total)
}
fn declaration(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut total = OwnerAllocation::default();
    value.fields(request, |name, raw| {
        match name {
            "contract_id" => add(&mut total, text(raw, request)?)?,
            "allowed_source_kinds"
            | "allowed_target_kinds"
            | "source_kind_ids"
            | "target_kind_ids" => add(
                &mut total,
                vector::<KindId>(raw, request, |_| Ok(OwnerAllocation::default()))?,
            )?,
            _ => {}
        }
        Ok(())
    })?;
    Ok(total)
}
fn aggregate(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut total = OwnerAllocation::default();
    value.fields(request, |name, raw| {
        if name != "source_relation" || !raw.is_map() {
            return Ok(());
        }
        raw.fields(request, |name, raw| {
            let bytes = match name {
                "relations" => vector::<KindId>(raw, request, |_| Ok(OwnerAllocation::default()))?,
                "derived_orbit" | "derived_components" => {
                    let mut bytes = OwnerAllocation::default();
                    raw.fields(request, |name, raw| {
                        if matches!(name, "schema" | "name") {
                            add(&mut bytes, text(raw, request)?)?;
                        }
                        Ok(())
                    })?;
                    bytes
                }
                _ => return Err(malformed()),
            };
            add(&mut total, bytes)
        })
    })?;
    Ok(total)
}
fn current_publication_storage(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    // Quote the named wire fields before Serde allocates. The same list must
    // destructure the storage owner exhaustively and preserve its field types.
    macro_rules! quote_fields {
        (kinds: [$($kind:ident),+], aspects: [$($aspect:ident),+], roster: $roster:ident) => {{
            const _: fn(CurrentPublicationStorage) =
                |CurrentPublicationStorage { $($kind,)+ $($aspect,)+ $roster }| {
                    $(let _: KindId = $kind;)+
                    $(let _: worth_foundational::facade::AspectIdentity = $aspect;)+
                    let _: Vec<KindId> = $roster;
                };
            let mut total = OwnerAllocation::default();
            value.fields(request, |name, raw| match name {
                stringify!($roster) => add(
                    &mut total,
                    vector::<KindId>(raw, request, |_| Ok(OwnerAllocation::default()))?,
                ),
                $(stringify!($kind))|+ | $(stringify!($aspect))|+ => Ok(()),
                _ => Err(malformed()),
            })?;
            Ok(total)
        }};
    }
    quote_fields! {
        kinds: [
            catalog_kind, publication_kind, edge_kind, position_kind, position_link,
            publication_link, member_link, edge_link, scope_link, input_link,
            origin_entry_kind, origin_entry_link
        ],
        aspects: [
            catalog_aspect, publication_aspect, edge_aspect, position_aspect,
            link_aspect, origin_entry_aspect
        ],
        roster: entity_kinds
    }
}
