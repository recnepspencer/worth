//! A declared naming scheme, lowered to the relational scheme it names.

use worth_query_decl::{lowering::NamingSchemeDecl, ProgramDecl};
use worth_relational::NamingScheme;

use crate::Error;

pub(crate) fn lower_scheme(
    program: &ProgramDecl,
    scheme: &NamingSchemeDecl,
) -> Result<NamingScheme, Error> {
    let name = scheme.name();
    let target = scheme.entity();
    let entity = program
        .entity(target)
        .ok_or(Error::Undeclared { name: target })?;
    let rules = scheme
        .split_rules()
        .iter()
        .map(|r| (r.role(), r.discriminator()))
        .collect();
    Ok(NamingScheme::entity(
        program.name(),
        name,
        scheme.version(),
        scheme.role_namespace(),
        entity.table(),
        rules,
    ))
}

/// The required public projection that witnesses a linked holder.
pub(crate) fn released(layout: &super::EntityLayout) -> Result<worth_id::SchemaAspectId, Error> {
    let at = layout
        .fields()
        .iter()
        .position(|f| f.is_public_projection() && !f.shape().is_optional())
        .ok_or(Error::Undeclared {
            name: layout.name(),
        })?;
    layout.aspect_of(at)
}

/// A standing occupies an ordinary derived aspect. Both the authored name
/// and the resolver's gate and lineage rows are dependencies of this node.
pub(super) fn lower_standings(
    layouts: &std::collections::BTreeMap<worth_id::TableId, super::EntityLayout>,
    schemes: &super::Schemes,
    mut builder: worth_relational::SchemaBuilder,
) -> Result<worth_relational::SchemaBuilder, Error> {
    use worth_query_decl::lowering::FieldType;
    use worth_query_decl::NameStanding;
    use worth_relational::{
        DerivedDecl, DerivedOutput, Observed, ProducerDefect, ProducerLabel, Reach, ResolvedName,
    };
    use worth_value::Value;

    for layout in layouts.values() {
        for field in layout.fields {
            let Some(source) = field.standing_source() else {
                continue;
            };
            let target = layout
                .fields
                .get(source)
                .ok_or(Error::Undeclared { name: field.name() })?;
            let (standing_slot, policy, within) = target.pick().ok_or(Error::Undeclared {
                name: target.name(),
            })?;
            let (scheme, decl) = target
                .name_scheme()
                .and_then(|s| schemes.get(s.name()))
                .copied()
                .ok_or(Error::Undeclared {
                    name: target.name(),
                })?;
            let input = layout.aspect_of(source)?;
            let aspect = layout.aspect_of(standing_slot)?;
            let named = layouts
                .values()
                .find(|other| other.name == decl.entity())
                .ok_or(Error::Undeclared {
                    name: decl.entity(),
                })?;
            let link = if let Some(at) = within {
                let owner = layout.aspect_of(at)?;
                builder = builder.pick_within(input, aspect, owner);
                Some((owner, released(named)?))
            } else {
                None
            };
            let optional = target.shape().is_optional();
            let policy_key = match policy {
                worth_query_decl::lowering::OnBroken::Ask => "ask",
                worth_query_decl::lowering::OnBroken::Clear => "clear",
                worth_query_decl::lowering::OnBroken::Block(gate) => gate,
            };
            let binding = worth_id::derive(
                worth_id::Domain::Declarations,
                &[
                    b"standing-v1",
                    &input.get().to_le_bytes(),
                    &scheme.to_le_bytes(),
                    decl.entity().as_bytes(),
                    &decl.version().to_le_bytes(),
                    policy_key.as_bytes(),
                    &link.map_or(0, |(id, _)| id.get()).to_le_bytes(),
                    &link.map_or(0, |(_, field)| field.get()).to_le_bytes(),
                    &[u8::from(optional)],
                ],
            );
            // One native posting partition per standing. Live and absent
            // values never obtain a document number or an index entry.
            builder = builder
                .index(worth_relational::IndexDecl::Multikey { aspect })
                .extract(
                    aspect,
                    worth_relational::Extractor::new(|input| {
                        let [value] = input.fields() else {
                            return Err(worth_relational::Error::Corrupt("invalid standing"));
                        };
                        let state = NameStanding::from_value(value)
                            .map_err(|_| worth_relational::Error::Corrupt("invalid standing"))?;
                        Ok(match state {
                            NameStanding::Live => Vec::new(),
                            NameStanding::Unresolved => vec![Value::Bool(true)],
                            NameStanding::Choose | NameStanding::Retired => {
                                vec![Value::Bool(false)]
                            }
                        })
                    })
                    .with_binding(binding),
                );
            if let Some(super::ClassSide::Child { via, .. }) = layout.class {
                builder = builder.partition_index(aspect, layout.aspect_of(via)?);
            }
            let standing = DerivedDecl::tracked(aspect, move |reads, row| {
                let cell = reads.get(row, input)?;
                let Some([Value::Name(name)]) = cell.as_deref() else {
                    if optional && cell.as_deref().is_none_or(<[_]>::is_empty) {
                        return Ok(DerivedOutput::Absent);
                    }
                    return Err(ProducerDefect::MissingRow.into());
                };
                let standing = match reads.resolve_complete(
                    **name,
                    scheme,
                    link.map(|(via, projection)| (row, via, projection)),
                )? {
                    None => NameStanding::Unresolved,
                    Some(ResolvedName::Exact(_)) => NameStanding::Live,
                    Some(ResolvedName::Ambiguous { .. } | ResolvedName::Plural(_)) => {
                        NameStanding::Choose
                    }
                    Some(ResolvedName::Retired { .. }) => NameStanding::Retired,
                };
                let value = standing.to_value().map_err(|_| ProducerDefect::Codec)?;
                Ok(DerivedOutput::Inline(vec![value]))
            })
            .labelled(ProducerLabel {
                producer: layout.name,
                field: Some(field.name()),
            });
            // The name gate can change when its writer closes, including
            // when the last holder leaves and there is no row left to read.
            builder =
                builder.derived(standing.observes(Observed::Names(named.table), Reach::Settled));
        }
    }
    Ok(builder)
}
