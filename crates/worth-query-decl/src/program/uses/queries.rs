use super::{
    Comparison, EntityDecl, Error, ExpressionFilter, FieldDecl, FieldId, FieldPolicy, IndexDecl,
    IndexKind, ParamOp, QueryDecl, ValueKind,
};

pub(super) fn check_query(
    query: &QueryDecl,
    entity: &EntityDecl,
    indexes: &[IndexDecl],
) -> Result<Option<ExpressionFilter>, Error> {
    for field in query.selected() {
        query_field(query, entity, *field, "a selected field")?;
    }
    // A sort key and a parameter both read the field's stored bytes.
    let sorts =
        (query.order_decls().iter()).map(|key| (key.field(), "a sort key".to_owned(), None));
    let params = (query.param_decls().iter()).map(|param| {
        (
            param.field(),
            format!("parameter `{}`", param.name()),
            Some(param.op()),
        )
    });
    for (id, what, op) in sorts.chain(params) {
        let field = query_field(query, entity, id, &what)?;
        let shape = field.shape();
        let refused = match op {
            None if shape.policy() == FieldPolicy::Secret => {
                Some("orders by a secret field; secrets never position rows")
            }
            _ if shape.policy() == FieldPolicy::Secret => {
                Some("compares a secret field; secrets are never selected by value")
            }
            _ if field.identity().evolves() => Some("reads the bytes of a field holding an evolving type, whose earlier layouts stay stored as written; read the field and order or compare its values"),
            None | Some(ParamOp::Compare(Comparison::Eq | Comparison::Ne) | ParamOp::Member) => None,
            Some(ParamOp::Overlaps { partition }) => {
                let matches = |index: &IndexDecl| {
                    index.on() == query.from() && matches!(index.kind(),
                        IndexKind::Spatial { field, partition: key }
                            if usize::from(field) == id.index() && key == partition)
                };
                if !indexes.iter().any(matches) {
                    let key = partition.and_then(|at| entity.field_decls().get(usize::from(at)))
                        .map_or(String::new(), |f| format!("{}; ", f.name()));
                    return Err(Error::invalid(query.name(),
                        format!("{what} needs a spatial index spatial({key}{})", field.name())));
                }
                None
            }
            Some(ParamOp::Compare(Comparison::StartsWith)) if shape.kind() != ValueKind::Text => {
                Some("takes a prefix of a field that is not text; compare it with `==` or `!=`")
            }
            Some(_) => (!shape.is_key()).then_some(
                "orders a field without an ordered encoding; compare it with `==` or `!=`",
            ),
        };
        if let Some(reason) = refused {
            return Err(Error::invalid(query.name(), format!("{what} {reason}")));
        }
    }
    query.admit_filter(entity)
}

/// The field of `query`'s entity that `field` addresses, refusing a field
/// of another row or past the entity's fields.
fn query_field<'e>(
    query: &QueryDecl,
    entity: &'e EntityDecl,
    field: FieldId,
    what: &str,
) -> Result<&'e FieldDecl, Error> {
    let declared = (field.row() == entity.name())
        .then(|| entity.field_decls().get(field.index()))
        .flatten();
    declared.ok_or_else(|| {
        Error::invalid(
            query.name(),
            format!(
                "{what} names field {} of `{}`, not a field of `{}`; bind it with `{}`'s own field constants",
                field.index(),
                field.row(),
                entity.name(),
                entity.name()
            ),
        )
    })
}
