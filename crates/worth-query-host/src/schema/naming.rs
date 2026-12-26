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
