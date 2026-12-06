//! Quote every genuine participant and source event in the current coupled grammar.
use super::*;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::coupled_authored::CanonicalCoupledAuthoredPublication;

pub(super) fn quote(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    optional(value, |value| {
        let mut bytes = shared_root::<CanonicalCoupledAuthoredPublication>()?;
        value.fields(request, |field, value| {
            let nested = match field {
                "sources" => {
                    let mut sources = OwnerAllocation::default();
                    value.fields(request, |variant, event| {
                        add(
                            &mut sources,
                            match variant {
                                "Edit" => written_sources(event, request, false)?,
                                "Settlement" => written_sources(event, request, true)?,
                                "Retirement" => corrective_sources(
                                    event,
                                    request,
                                    "later",
                                    super::cascades::authored,
                                )?,
                                "Restoration" => corrective_sources(
                                    event,
                                    request,
                                    "later",
                                    super::cascades::restoration,
                                )?,
                                "MemberEditRetirement" => corrective_sources(
                                    event,
                                    request,
                                    "sources",
                                    super::cascades::authored,
                                )?,
                                "MemberEditRestoration" => corrective_sources(
                                    event,
                                    request,
                                    "sources",
                                    super::cascades::restoration,
                                )?,
                                _ => return Err(Refusal::NonCanonicalPayload),
                            },
                        )
                    })?;
                    sources
                }
                "participants" => vector_with_storage(
                    value,
                    request,
                    CanonicalCoupledAuthoredPublication::participant_decode_storage,
                    |part| {
                        let mut bytes = OwnerAllocation::default();
                        part.fields(request, |field, value| {
                            add(
                                &mut bytes,
                                match field {
                                    "origin" => super::required_output::origin(value, request)?,
                                    "retirement" => super::cascades::producer(value, request)?,
                                    "participation" => OwnerAllocation::default(),
                                    _ => return Err(Refusal::NonCanonicalPayload),
                                },
                            )
                        })?;
                        Ok(bytes)
                    },
                )?,
                _ => return Err(Refusal::NonCanonicalPayload),
            };
            add(&mut bytes, nested)
        })?;
        Ok(bytes)
    })
}

fn corrective_sources(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
    source_field: &'static str,
    prefix_quote: impl Fn(
        BorrowedPayload<'_>,
        &ExecutionRequest<'_, '_>,
    ) -> Result<OwnerAllocation, Refusal>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    let (mut prefix, mut later) = (false, false);
    let mut source_seen = false;
    value.fields(request, |field, value| {
        let nested = match field {
            "prefix" if !prefix => {
                prefix = true;
                prefix_quote(value, request)?
            }
            field if field == source_field && !later => {
                later = true;
                vector::<
                    worth_relational_contracts::internal_port::identity::data::record_ids::EntityId,
                >(value, request, |_| {
                    source_seen = true;
                    Ok(OwnerAllocation::default())
                })?
            }
            _ => return Err(Refusal::NonCanonicalPayload),
        };
        add(&mut bytes, nested)
    })?;
    if !prefix || !later || (source_field == "sources" && !source_seen) {
        return Err(Refusal::NonCanonicalPayload);
    }
    Ok(bytes)
}

fn written_sources(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
    settlement: bool,
) -> Result<OwnerAllocation, Refusal> {
    use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;
    let mut bytes = OwnerAllocation::default();
    let (mut authored, mut dependents, mut body) = (None, None, None);
    let mut partition = false;
    value.fields(request, |field, value| {
        let mut nonempty = false;
        let nested = match field {
            "output_partition" if !settlement && !partition => {
                partition = true;
                edit_partition(value, request)?
            }
            "body_commands" if settlement && body.is_none() => {
                let allocation = vector::<u64>(value, request, |_| {
                    nonempty = true;
                    Ok(OwnerAllocation::default())
                })?;
                body = Some(nonempty);
                allocation
            }
            "sources" | "dependent_sources" => {
                let target = if field == "sources" {
                    &mut authored
                } else {
                    &mut dependents
                };
                if target.is_some() || (!settlement && field == "dependent_sources") {
                    return Err(Refusal::NonCanonicalPayload);
                }
                let allocation = vector::<EntityId>(value, request, |_| {
                    nonempty = true;
                    Ok(OwnerAllocation::default())
                })?;
                *target = Some(nonempty);
                allocation
            }
            _ => return Err(Refusal::NonCanonicalPayload),
        };
        add(&mut bytes, nested)
    })?;
    match (authored, dependents, body) {
        (Some(true), None, None) if !settlement => Ok(bytes),
        (Some(wrote), derived, Some(commands))
            if settlement && (wrote || derived == Some(true)) && (!wrote || commands) =>
        {
            Ok(bytes)
        }
        _ => Err(Refusal::NonCanonicalPayload),
    }
}

fn edit_partition(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::coupled_authored::output_partition::EditWriteOwner;
    let mut writes = None;
    value.fields(request, |field, value| {
        if field != "writes" || writes.is_some() {
            return Err(Refusal::NonCanonicalPayload);
        }
        writes = Some(vector::<EditWriteOwner>(value, request, |_| Ok(OwnerAllocation::default()))?);
        Ok(())
    })?;
    writes.ok_or(Refusal::NonCanonicalPayload)
}
