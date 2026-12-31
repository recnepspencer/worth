//! Only an authored, open route may determine the presence of a path.
use super::assemble::Catalog;
use crate::{
    decl::IndexKind, decl::RowScope, program::SettledKey, row::FieldDecl, row::FieldId, Error,
};
use worth_authz::FieldPolicy;
use worth_value::GraphLaw;

pub(super) fn check(catalog: &Catalog<'_>) -> Result<(), Error> {
    let parts = catalog.parts;
    for row in parts.settled {
        row.layout().check_tables()?;
        if super::pairs::producers(catalog, row) != 1 {
            return Err(Error::invalid(
                row.name(),
                "a settled row needs exactly one producer",
            ));
        }
    }
    for path in parts.path_producers {
        let name = path.name();
        let invalid = |why| Error::invalid(name, why);
        let field = |id: FieldId| {
            let entity = catalog.entity(name, id.row())?;
            let decl = entity
                .field_decls()
                .get(id.index())
                .ok_or_else(|| invalid("unknown path field"))?;
            if entity.scope() != RowScope::Branch || decl.shape().policy() != FieldPolicy::Open {
                return Err(invalid("paths read only open branch fields"));
            }
            Ok(decl)
        };
        let reference = |decl: &FieldDecl, target| {
            let shape = decl.shape();
            !shape.is_optional()
                && shape.target() == Some(target)
                && shape.policy() == FieldPolicy::Open
        };
        if path.max_depth > 64 || !parts.settled.contains(&path.row) {
            return Err(invalid(
                "paths require a declared settled row and depth at most 64",
            ));
        }
        let container = path.inward.to();
        if !parts.relations.contains(&path.inward)
            || !path.inward.graph_laws().iter().any(|law| {
                matches!(
                    law,
                    GraphLaw::Cardinality {
                        max_out: Some(1),
                        ..
                    }
                )
            })
            || catalog.entity(name, container)?.scope() != RowScope::Branch
            || !reference(field(path.root)?, container)
        {
            return Err(invalid(
                "the root and single-target inward relation must reach the same container",
            ));
        }
        let step = catalog.entity(name, path.inward.from())?;
        if step.scope() != RowScope::Branch
            || !parts.indexes.contains(&path.steps)
            || path.steps.on() != step.name()
            || !matches!(path.steps.kind(), IndexKind::Ordered { fields: [key] }
                if step.field_decls().get(usize::from(*key)).is_some_and(|d| reference(d, container)))
        {
            return Err(invalid(
                "steps need an ordered index on their open container reference",
            ));
        }
        let fields = path.row.layout().field_decls();
        let SettledKey::Path { root, terminal } = path.row.key() else {
            return Err(invalid("a path producer settles a row keyed by its root"));
        };
        if !fields
            .get(usize::from(root))
            .is_some_and(|d| reference(d, path.root.row()))
            || fields
                .iter()
                .any(|d| d.shape().policy() != FieldPolicy::Open)
        {
            return Err(invalid("a path has open fields partitioned by its root"));
        }
        if let Some(at) = terminal
            && (at == root
                || !fields
                    .get(usize::from(at))
                    .is_some_and(|d| reference(d, container)))
        {
            return Err(invalid(
                "a path terminal must be a distinct open reference to the inward container",
            ));
        }
        if path
            .probes
            .iter()
            .any(|index| !parts.indexes.contains(index))
        {
            return Err(invalid("a path probes a declared index"));
        }
        for &read in path.reads {
            field(read)?;
        }
        for input in path.linked {
            if !parts.relations.contains(input.relation())
                || input.back().is_some()
                || input.keyed_child().is_some()
                || input.field().row() != input.end()
                || !field(input.field())?.is_public_projection()
            {
                return Err(invalid("a path link requires a released projection"));
            }
        }
    }
    Ok(())
}
