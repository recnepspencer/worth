use super::*;

pub(super) fn check_fields(
    catalog: &Catalog<'_>,
    row: &'static str,
    scope: RowScope,
    fields: &[FieldDecl],
) -> Result<(), Error> {
    for field in fields {
        let Some(target) = field.shape().target() else {
            continue;
        };
        let target = catalog.entity(row, target)?;
        if !may_reference(scope, target.scope()) {
            return Err(Error::invalid(
                row,
                format!(
                    "field `{}` points from {scope:?} rows into {:?} rows, which outlive or fork differently; keep references within a scope, or from branch rows to home rows",
                    field.name(),
                    target.scope()
                ),
            ));
        }
    }
    Ok(())
}

/// A key: at least one field, each an orderable key that is neither a
/// merged total nor a secret.
pub(super) fn check_key(
    row: &'static str,
    fields: &[FieldDecl],
    key: impl ExactSizeIterator<Item = usize>,
    what: &str,
) -> Result<(), Error> {
    if key.len() == 0 {
        return Err(Error::invalid(
            row,
            format!("{what} names at least one field"),
        ));
    }
    for index in key {
        let field = fields
            .get(index)
            .ok_or_else(|| Error::invalid(row, format!("{what} names an undeclared field")))?;
        let shape = field.shape();
        if !shape.is_key()
            || shape.merge() == MergeLaw::DeltaSum
            || shape.policy() == FieldPolicy::Secret
        {
            return Err(Error::invalid(
                row,
                format!("field `{}` cannot be in {what}: keys are orderable, not merged totals and not secret", field.name()),
            ));
        }
    }
    Ok(())
}

/// Each unique key is a valid key declared once, either scoped or global:
/// a field set both scoped and global would make the global constraint's
/// existence signal look optional.
pub(super) fn check_unique(entity: &EntityDecl) -> Result<(), Error> {
    let mut keys: BTreeMap<Vec<usize>, bool> = BTreeMap::new();
    for unique in entity.unique_decls() {
        check_key(
            entity.name(),
            entity.field_decls(),
            unique.fields(),
            "a unique constraint",
        )?;
        let mut key: Vec<usize> = unique.fields().collect();
        key.sort_unstable();
        if key
            .windows(2)
            .any(|pair| matches!(pair, [left, right] if left == right))
        {
            return Err(Error::invalid(
                entity.name(),
                "a unique constraint names one field twice",
            ));
        }
        if let Some(global) = keys.insert(key, unique.is_global()) {
            let reason = if global == unique.is_global() {
                "a unique constraint is declared twice"
            } else {
                "one key is declared both `unique` (within each disclosure scope) and `unique_global` (across scopes); keep exactly one: global uniqueness is an explicit opt-in that reveals existence across scopes"
            };
            return Err(Error::invalid(entity.name(), reason));
        }
    }
    Ok(())
}

pub(super) fn check_owner(catalog: &Catalog<'_>, entity: &EntityDecl) -> Result<(), Error> {
    let Some(owner) = entity.owner() else {
        return Ok(());
    };
    let parent = catalog.entity(entity.name(), owner.parent())?;
    if parent.scope() != entity.scope() {
        return Err(Error::invalid(
            entity.name(),
            "an owned entity lives in its owner's scope",
        ));
    }
    if let Some(key) = owner.key() {
        if entity
            .field_decls()
            .get(key)
            .is_some_and(FieldDecl::contains_label)
        {
            return Err(Error::invalid(
                entity.name(),
                "a display label cannot address an owned child",
            ));
        }
        check_key(
            entity.name(),
            entity.field_decls(),
            [key].into_iter(),
            "an owned child key",
        )?;
    }
    let mut chain = BTreeSet::from([entity.name()]);
    let mut next = Some(owner.parent());
    while let Some(name) = next {
        if !chain.insert(name) {
            return Err(Error::invalid(
                entity.name(),
                "ownership forms a cycle; an entity cannot own its own ancestor",
            ));
        }
        next = catalog
            .entity(entity.name(), name)?
            .owner()
            .map(|owner| owner.parent());
    }
    Ok(())
}

pub(super) fn check_relation(catalog: &Catalog<'_>, relation: &RelationDecl) -> Result<(), Error> {
    let from = catalog.entity(relation.name(), relation.from())?;
    let to = catalog.entity(relation.name(), relation.to())?;
    if from.scope() != to.scope() && !relation.has(GraphLaw::CrossContext) {
        return Err(Error::invalid(
            relation.name(),
            "its endpoints live in different row scopes; declare `cross_context` if edges may cross them",
        ));
    }
    if !may_reference(from.scope(), to.scope()) {
        return Err(Error::invalid(relation.name(), HOME_TO_BRANCH));
    }
    check_fields(
        catalog,
        relation.name(),
        from.scope(),
        relation.field_decls(),
    )?;
    let mut max_in = None;
    let mut min_in = None;
    for law in relation.graph_laws() {
        match *law {
            GraphLaw::Cardinality {
                max_out: None,
                max_in: None,
            } => {
                return Err(Error::invalid(
                    relation.name(),
                    "a cardinality law bounds max_out, max_in or both",
                ));
            }
            GraphLaw::Cardinality { max_in: bound, .. } => max_in = bound,
            GraphLaw::MinReachability(bound) => min_in = Some(bound),
            GraphLaw::Acyclic
            | GraphLaw::NoSelfEdge
            | GraphLaw::UniqueEdge
            | GraphLaw::OnDelete(_)
            | GraphLaw::CrossContext
            | GraphLaw::Symmetric
            | GraphLaw::SamePartition
            | GraphLaw::ReachableFrom(_)
            | GraphLaw::Owned => {}
        }
    }
    if let (Some(max_in), Some(min_in)) = (max_in, min_in)
        && min_in > max_in
    {
        return Err(Error::invalid(
            relation.name(),
            "min_reachability exceeds max_in, so no graph satisfies both",
        ));
    }
    Ok(())
}
