use super::{ActionSubject, Schema};
use crate::Error;
use worth_authz::{Audience, Authorizer, Disclosure, FactReader, RowRef};
use worth_id::{SchemaAspectId, TableId};

impl Schema {
    pub(crate) fn is_isolated(&self, aspect: SchemaAspectId) -> bool {
        self.0.isolated.contains(&aspect)
    }

    pub fn has_isolated(&self) -> bool {
        !self.0.isolated.is_empty()
    }

    /// Whether rows use their disclosure owner's cluster, including emitted children.
    pub fn in_disclosure_class(&self, table: TableId) -> bool {
        self.classes().class_of(table).is_some()
    }

    pub fn disclosure_owner_table(&self, table: TableId) -> bool {
        self.classes().class_of(table) == Some(table)
    }

    pub(crate) fn disclosed_output(&self, table: TableId) -> bool {
        self.emitted(table) && self.classes().child(table).is_some()
    }

    pub(crate) fn observes_subject(
        &self,
        disclosure: &Disclosure<'_>,
        row: RowRef,
    ) -> Result<Option<ActionSubject>, Error> {
        Ok(ActionSubject::observe(&self.0.aspects, disclosure, row)?)
    }

    pub(crate) fn require_action_subject(
        &self,
        facts: &dyn FactReader,
        actor: Audience,
        row: RowRef,
    ) -> Result<ActionSubject, Error> {
        let access = Authorizer::new(facts, self.policy()).access(actor)?;
        self.observes_subject(&Disclosure::at_head(access), row)?
            .ok_or(Error::UnknownEntity(row.entity()))
    }
}

impl Schema {
    /// Even an open pick, standing or dependent output requires sight of
    /// every linked owner. A released projection alone grants no such sight.
    pub fn pick_disclosed(
        &self,
        rows: &crate::rows::RowSpace,
        disclosure: &Disclosure<'_>,
        id: worth_id::EntityId,
        aspect: SchemaAspectId,
    ) -> Result<bool, Error> {
        for &link in self.pick_links(aspect) {
            let Some(owner) = rows.pick_owner(id, link)? else {
                return Ok(false);
            };
            let Some(place) = rows.placement(owner)? else {
                return Ok(false);
            };
            if !disclosure
                .row(
                    RowRef::new(owner, place.scope),
                    &worth_authz::RowShape::new([]),
                )?
                .is_visible()
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn all_picks_disclosed(
        &self,
        rows: &crate::rows::RowSpace,
        disclosure: &Disclosure<'_>,
        id: worth_id::EntityId,
    ) -> Result<bool, Error> {
        for &aspect in self.0.pick_links.keys() {
            if self.aspect(aspect)?.table() == id.table()
                && !self.pick_disclosed(rows, disclosure, id, aspect)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// A settled answer can encode the entire choice, including candidate IDs.
/// Carry the subject's linked-owner requirements through declared scalar
/// dependencies, even when the stored answer itself has an open field policy.
pub(super) fn bind_pick_links(catalog: &mut super::Catalog) -> Result<(), Error> {
    if catalog.pick_links.is_empty() {
        return Ok(());
    }
    let mut readers = std::collections::BTreeMap::new();
    for decl in &catalog.derived {
        // A released fold explicitly authorizes its summary. Its operands
        // remain confined to the trusted fold driver.
        if decl.folds.is_some() {
            continue;
        }
        // An editable expression's envelope includes unrelated picks on
        // the row and its owner. An actual linked read still has to pass
        // admit_point, which refuses it without the matching output fence.
        if decl.formula == Some(super::derived::FormulaInputs::Editable) {
            continue;
        }
        // Private projections (including reduction leaves) take their
        // inputs from the projected aspect, outside the producer callback.
        let output = catalog
            .aspects
            .get(&decl.output())
            .ok_or(Error::UnknownAspect(decl.output()))?;
        for &source in output.index_sources() {
            readers.entry(source).or_insert_with(Vec::new).push(decl);
        }
        for (input, _) in decl.observations() {
            if let super::Observed::Aspect(source) = input {
                readers.entry(source).or_insert_with(Vec::new).push(decl);
            }
        }
    }
    let mut pending: Vec<_> = catalog
        .pick_links
        .iter()
        .flat_map(|(&source, links)| links.iter().map(move |&link| (source, link, source)))
        .collect();
    while let Some((source, link, pick)) = pending.pop() {
        for decl in readers.get(&source).into_iter().flatten() {
            let output = decl.output();
            if catalog.aspects.get(&source).map(|a| a.table())
                != catalog.aspects.get(&output).map(|a| a.table())
                || !decl.emits.is_empty()
                || !decl.links.is_empty()
            {
                return Err(Error::LinkedPick {
                    producer: decl.label,
                    pick,
                });
            }
            let links = catalog.pick_links.entry(output).or_default();
            if !links.contains(&link) {
                links.push(link);
                pending.push((output, link, pick));
            }
        }
    }
    Ok(())
}

/// The host supplies its verified transition predicate with the typed
/// column. Membership always comes from the installed class graph.
pub(crate) struct Freeze {
    pub(crate) state: SchemaAspectId,
    pub(crate) variant: worth_value::Value,
    pub(crate) guard: fn(bool, bool, bool) -> bool,
}

impl super::SchemaBuilder {
    /// Declare the owning relation for an owned_by child. An ordinary
    /// relation may cascade with GraphLaw::Owned without being the
    /// entity's declared parent (for example, a tree within one table).
    pub fn owned_by(mut self, child: TableId, parent: TableId, kind: u32) -> Self {
        use worth_value::GraphLaw;
        self.0.owned_by.insert(child, (parent, kind));
        self.relation(super::RelationDecl::new(kind, parent, child).laws(&[
            GraphLaw::NoSelfEdge,
            GraphLaw::Owned,
            GraphLaw::Cardinality {
                max_out: None,
                max_in: Some(1),
            },
        ]))
    }

    pub fn frozen_when(
        mut self,
        root: TableId,
        state: SchemaAspectId,
        variant: worth_value::Value,
        guard: fn(bool, bool, bool) -> bool,
    ) -> Self {
        self.0.freezes.insert(
            root,
            Freeze {
                state,
                variant,
                guard,
            },
        );
        self
    }
}

pub(super) fn validate_freezes(catalog: &super::Catalog) -> Result<(), Error> {
    if catalog.freezes.is_empty() {
        return Ok(());
    }
    // Each co-disclosure chain is already acyclic. An ownership edge may
    // attach one such chain below another, so check the joins as well.
    for (&child, &(parent, kind)) in &catalog.owned_by {
        let relation = catalog
            .relations
            .get(&kind)
            .ok_or(Error::UnknownRelation(kind))?;
        if catalog.classes.child(child).is_some()
            || !relation.owned()
            || (relation.from(), relation.to()) != (parent, child)
        {
            return Err(Error::Schema(
                "a frozen class requires a unique ownership path",
            ));
        }
        let mut at = child;
        let mut seen = std::collections::BTreeSet::new();
        while let Some(&(parent, _)) = catalog.owned_by.get(&at) {
            if !seen.insert(at) {
                return Err(Error::Schema("ownership forms a cycle"));
            }
            at = catalog.classes.class_of(parent).unwrap_or(parent);
        }
    }
    for (&root, rule) in &catalog.freezes {
        let aspect = catalog
            .aspects
            .get(&rule.state)
            .ok_or(Error::UnknownAspect(rule.state))?;
        if aspect.table() != root
            || catalog.classes.child(root).is_some()
            || catalog.owned_by.contains_key(&root)
            || catalog.emitted.contains_key(&root)
            || catalog.derived_by_output.contains_key(&rule.state)
            || !matches!(rule.variant, worth_value::Value::Bytes(_))
            || aspect.policies() != [worth_authz::FieldPolicy::Open]
        {
            return Err(Error::Schema(
                "a freeze requires an authored state on a class root",
            ));
        }
    }
    Ok(())
}

impl Schema {
    pub(crate) fn freeze(&self, table: TableId) -> Option<&Freeze> {
        let mut root = self.classes().class_of(table).unwrap_or(table);
        while let Some((parent, _)) = self.owned_by(root) {
            root = self.classes().class_of(parent).unwrap_or(parent);
        }
        self.0.freezes.get(&root)
    }

    pub(crate) fn owned_by(&self, child: TableId) -> Option<(TableId, u32)> {
        self.0.owned_by.get(&child).copied()
    }

    pub(crate) fn has_freezes(&self) -> bool {
        !self.0.freezes.is_empty()
    }

    /// Bind the state coordinate and fingerprinted variant bytes in root order.
    pub fn bind_freezes(&self, mut hash: worth_id::Derivation) -> worth_id::Derivation {
        for (table, rule) in &self.0.freezes {
            if let worth_value::Value::Bytes(bytes) = &rule.variant {
                hash = hash
                    .framed(b"frozen_when")
                    .fixed(&table.get().to_le_bytes())
                    .fixed(&rule.state.get().to_le_bytes())
                    .framed(bytes.as_bytes());
            }
        }
        hash
    }
}
