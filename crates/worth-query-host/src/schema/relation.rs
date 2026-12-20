//! Lower declared graph laws and bind any corresponding source field.
use super::{entity, DeclRelation, Error, ProgramDecl, RelationDecl, RelationKind, RowScope};

pub(super) fn lower_relation(
    program: &ProgramDecl,
    decl: &DeclRelation,
    inherited: &[RelationKind],
) -> Result<RelationDecl, Error> {
    if decl.target_ability().is_some() && inherited.contains(&decl.kind()) {
        return Err(Error::unsupported(
            decl.name(),
            "the policy inherits grants through this relation, so a link would hand the target's audience rights on the source; a relation linking by target_ability carries no inheritance",
        ));
    }
    if decl.validity_fields() != (None, None) {
        return Err(Error::unsupported(
            decl.name(),
            "the spine does not yet decide an edge by its validity window, so the window would be silently ignored; declare the relation without valid_from or expires_at",
        ));
    }
    if !decl.field_decls().is_empty() && !decl.is_identifiable() {
        return Err(Error::unsupported(
            decl.name(),
            "an edge payload lives on an identified edge: declare the relation `identifiable`",
        ));
    }
    let table = |name: &'static str| match program.entity(name) {
        Some(entity) if entity.scope() == RowScope::Branch => Ok(entity.table()),
        Some(_) => Err(Error::unsupported(
            decl.name(),
            "a relation joins branch entities; reference a home row by an entity field",
        )),
        None => Err(Error::Undeclared { name }),
    };
    let mut lowered = RelationDecl::new(decl.kind().get(), table(decl.from())?, table(decl.to())?)
        .laws(decl.graph_laws());
    if let Some(ability) = decl.target_ability() {
        lowered = lowered.target_ability(ability);
    }
    Ok(match decl.is_identifiable() {
        true => lowered.identified_by(entity::endpoints_aspect(decl.name())),
        false => lowered,
    })
}
