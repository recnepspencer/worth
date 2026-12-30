//! Derived and formula fields. Assembly admits each derived field's
//! expression against its row's co-disclosure scope (see
//! [`crate::Formula`]) and refuses a chain of derived fields that reads
//! itself; a formula field's source is admitted when it is written, so
//! here only its shape is checked. A derived field reads no formula
//! field, so every cycle a written formula could close passes through
//! formula fields alone, and the write that would close one is refused.

use crate::{
    reads_itself, EntityDecl, Error, Formula, FormulaRead, IndexKind, MergeLaw, RowScope,
    UniqueDecl,
};

use super::assemble::Catalog;

pub(super) fn check_formulas(
    catalog: &Catalog<'_>,
    expressions: &mut super::assembled::Expressions,
) -> Result<(), Error> {
    let parts = catalog.parts;
    let others = (parts.relations.iter().map(|r| (r.name(), r.field_decls())))
        .chain(parts.records.iter().map(|r| (r.name(), r.field_decls())))
        .chain(parts.actions.iter().map(|a| (a.name(), a.field_decls())));
    for (name, fields) in others {
        if fields
            .iter()
            .any(|f| f.is_derived() || f.formula().is_some())
        {
            return Err(Error::invalid(
                name,
                "derived and formula fields are an entity's",
            ));
        }
    }
    let entities = catalog.parts.entities;
    for entity in entities {
        let fields = entity.field_decls();
        let mut derived = vec![None; fields.len()];
        for (index, field) in fields.iter().enumerate() {
            let refuse = |reason: String| {
                Error::invalid(entity.name(), format!("field `{}`: {reason}", field.name()))
            };
            let computed = field.is_derived() || field.formula().is_some();
            if computed && entity.scope() != RowScope::Branch {
                return Err(refuse(
                    "a derived or formula field is a branch row's".to_owned(),
                ));
            }
            if field.formula().is_some() && field.shape().is_optional() {
                return Err(refuse(
                    "a formula field is required; its source may not be empty".to_owned(),
                ));
            }
            if !field.is_derived() {
                continue;
            };
            if (field.shape().is_optional() && field.standing_source().is_none())
                || field.members().is_some()
                || field.formula().is_some()
                || field.shape().merge() == MergeLaw::DeltaSum
            {
                return Err(refuse(
                    "a derived field is a required scalar, not a counter".to_owned(),
                ));
            }
            let keyed = |unique: &UniqueDecl| unique.fields().any(|f| f == index);
            if entity.unique_decls().iter().any(keyed)
                || entity.owner().and_then(|owner| owner.key()) == Some(index)
                || (parts.indexes.iter().chain(parts.declared_indexes()))
                    .any(|decl| decl.on() == entity.name() && composite(decl.kind(), index))
            {
                return Err(refuse(
                    "a derived field keys no uniqueness constraint, owned key or composite \
                     index; key the fields it reads"
                        .to_owned(),
                ));
            }
            let Some(source) = field.derivation() else {
                continue;
            };
            let formula = Formula::admit(entities, entity, index, source)
                .map_err(|error| refuse(error.reason().to_owned()))?;
            if formula
                .reads()
                .iter()
                .any(|read| reads_formula(entities, entity, *read))
            {
                return Err(refuse("a derived field reads no formula field".to_owned()));
            }
            if let Some(slot) = derived.get_mut(index) {
                *slot = Some(formula.own_reads().collect::<Vec<_>>());
            }
            expressions.formulas.insert((entity.name(), index), formula);
        }
        for (index, field) in fields.iter().enumerate() {
            let read = |field: usize| Ok::<_, Error>(derived.get(field).cloned().flatten());
            if derived.get(index).is_some_and(Option::is_some) && reads_itself(index, read)? {
                return Err(Error::invalid(
                    entity.name(),
                    format!(
                        "field `{}`: a cycle: its derivation reads its own value",
                        field.name()
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Whether `read`, of a formula over a row of `entity`, is a formula
/// field.
fn reads_formula(entities: &[EntityDecl], entity: &EntityDecl, read: FormulaRead) -> bool {
    let (decl, index) = match read {
        FormulaRead::Own(index) => (Some(entity), index),
        FormulaRead::Owner(index) => {
            let owner = entity.disclosure_owner().map(|class| class.owner());
            (entities.iter().find(|e| Some(e.name()) == owner), index)
        }
    };
    decl.and_then(|decl| decl.field_decls().get(index))
        .is_some_and(|field| field.formula().is_some())
}

/// Whether `kind` keys `field` in a composite the host derives from the
/// written row, which a derived field's settled value never reaches.
fn composite(kind: IndexKind, field: usize) -> bool {
    let keys = |fields: &[u16]| fields.iter().any(|f| usize::from(*f) == field);
    match kind {
        IndexKind::GroupSum {
            owner,
            bucket,
            amount,
            ..
        } => keys(&[owner, bucket, amount]),
        IndexKind::Interval { start, end } => keys(&[start, end]),
        IndexKind::Spatial {
            field: key,
            partition,
        } => keys(&[key]) || keys(partition.as_slice()),
        IndexKind::Bm25 { fields, .. } | IndexKind::Ordered { fields } => {
            fields.len() > 1 && keys(fields)
        }
        IndexKind::Each { .. } | IndexKind::Postings { .. } => false,
    }
}
