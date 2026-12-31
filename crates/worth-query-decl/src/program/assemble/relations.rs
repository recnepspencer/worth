use super::{
    check_fields, check_key, may_reference, BTreeSet, Catalog, EntityDecl, Error, FieldDecl,
    GraphLaw, RelationDecl, HOME_TO_BRANCH,
};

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

pub(in crate::program) fn check_topological_ranks(catalog: &Catalog<'_>) -> Result<(), Error> {
    let parts = catalog.parts;
    let mut seen = BTreeSet::new();
    for reach in parts.reaches {
        let over = reach.over();
        if !parts.entities.contains(&over)
            || reach.along().is_empty()
            || !parts.topological_ranks.iter().any(|rule| {
                rule.rank_field().row() == over.name()
                    && reach.along().iter().all(|edge| rule.edges().contains(edge))
            })
        {
            return Err(Error::invalid(
                reach.name(),
                "reach requires edges of one installed topological rank on its table",
            ));
        }
    }
    for rule in parts.topological_ranks {
        let field = rule.rank_field();
        let name = field.row();
        let entity = catalog.entity(name, name)?;
        if !seen.insert(name) {
            return Err(Error::invalid(name, "only one topological rank per table"));
        }
        if !entity.field_decls().get(field.index()).is_some_and(|f| {
            f.identity() == <u64 as crate::FieldType>::IDENTITY && !f.is_computed()
        }) || !parts
            .producers
            .iter()
            .any(|p| p.rank().is_some_and(|(rank, _)| rank == field))
        {
            return Err(Error::invalid(
                name,
                "topological order requires the ranked producer's authored u64 field",
            ));
        }
        let owner = rule.owner();
        if owner.is_identifiable()
            || !parts.relations.contains(owner)
            || owner.from() != name
            || entity
                .disclosure_owner()
                .is_none_or(|o| o.owner() != owner.to())
        {
            return Err(Error::invalid(
                name,
                "an anonymous topological owner must link the ranked table to its disclosure owner",
            ));
        }
        if rule.edges().is_empty()
            || rule.edges().iter().any(|edge| {
                edge.is_identifiable()
                    || !parts.relations.contains(edge)
                    || edge.from() != name
                    || edge.to() != name
                    || edge.has(GraphLaw::Symmetric)
            })
        {
            return Err(Error::invalid(
                name,
                "topological edges must be declared anonymous directed relations on the ranked table",
            ));
        }
    }
    Ok(())
}
