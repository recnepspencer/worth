//! A declared naming scheme, lowered to the relational scheme it names.

use worth_query_decl::{NamingSchemeDecl, ProgramDecl};
use worth_relational::NamingScheme;

use crate::Error;

pub(crate) fn lower_scheme(
    program: &ProgramDecl,
    scheme: &NamingSchemeDecl,
) -> Result<NamingScheme, Error> {
    let name = scheme.name();
    if scheme.split_rules().is_empty() {
        return Ok(NamingScheme::new(worth_id::name_id("scheme", name)));
    }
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

/// A standing occupies an ordinary derived aspect. Both the authored name
/// and the resolver's gate and lineage rows are dependencies of this node.
pub(super) fn lower_standings(
    layouts: &std::collections::BTreeMap<worth_id::TableId, super::EntityLayout>,
    schemes: &super::Schemes,
    mut builder: worth_relational::SchemaBuilder,
) -> Result<worth_relational::SchemaBuilder, Error> {
    use worth_query_decl::{FieldType, NameStanding};
    use worth_relational::{DerivedDecl, DerivedOutput, ResolvedName, Unproduced};
    use worth_value::Value;

    for layout in layouts.values() {
        for (index, field) in layout.fields.iter().enumerate() {
            let Some(source) = field.standing_source() else {
                continue;
            };
            let target = layout
                .fields
                .get(source)
                .ok_or(Error::Undeclared { name: field.name() })?;
            let scheme = target
                .name_scheme()
                .map(|s| {
                    schemes
                        .get(s.name())
                        .map(|(id, _)| *id)
                        .ok_or(Error::Undeclared { name: s.name() })
                })
                .transpose()?;
            let input = layout.aspect_of(source)?;
            builder = builder.derived(DerivedDecl::tracked(
                layout.aspect_of(index)?,
                move |reads, row| {
                    let cell = reads.get(row, input)?;
                    let Some([Value::Name(name)]) = cell.as_deref() else {
                        return Err(Unproduced::refused("missing persistent name field"));
                    };
                    let standing = match reads.resolve_complete(**name, scheme)? {
                        None => NameStanding::Unresolved,
                        Some(ResolvedName::Exact(_)) => NameStanding::Live,
                        Some(ResolvedName::Ambiguous { .. } | ResolvedName::Plural(_)) => {
                            NameStanding::Choose
                        }
                        Some(ResolvedName::Retired { .. }) => NameStanding::Retired,
                    };
                    let value = standing
                        .to_value()
                        .map_err(|e| Unproduced::refused(e.to_string()))?;
                    Ok(DerivedOutput::Inline(vec![value]))
                },
            ));
        }
    }
    Ok(builder)
}
