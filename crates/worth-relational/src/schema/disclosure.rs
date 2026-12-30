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

/// The host supplies its verified transition predicate with the typed
/// column. Membership always comes from the installed class graph.
pub(crate) struct Freeze {
    pub(crate) state: SchemaAspectId,
    pub(crate) variant: worth_value::Value,
    pub(crate) guard: fn(bool, bool, bool) -> bool,
}

impl super::SchemaBuilder {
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
    for (&root, rule) in &catalog.freezes {
        let aspect = catalog
            .aspects
            .get(&rule.state)
            .ok_or(Error::UnknownAspect(rule.state))?;
        if aspect.table() != root
            || catalog.classes.child(root).is_some()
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
        self.0
            .freezes
            .get(&self.classes().class_of(table).unwrap_or(table))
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
