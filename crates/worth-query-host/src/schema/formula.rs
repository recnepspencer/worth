//! Derived and formula fields on the spine. A derived field's aspect is
//! the output of its declared expression; a formula field keeps its source
//! in its own aspect and its value in an output aspect beside it. Each is
//! settled in the commit that changes what it reads, in the spine's one
//! settlement pass, reading exactly the field aspects its formula names:
//! the row's, and its owner's through the field naming it. A value that
//! comes out equal stops there. A formula that no longer admits (a merge
//! may join two edits that close a cycle) or fails to evaluate refuses
//! the commit.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, TableId};
use worth_query_decl::{admit_written, EntityDecl, Formula, FormulaRead, ProgramDecl, RowScope};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, SchemaBuilder, Unproduced,
};
use worth_value::Value;

use super::entity::FieldSlot;
use super::{aspect_id, EntityLayout};
use crate::Error;

/// The cells a formula over one entity's rows reads: each field's value
/// (a formula field's evaluated value), each field's stored cell (a formula
/// field's source), the owner's fields' values, and the field naming the
/// owner.
struct RowCells {
    values: Vec<FieldSlot>,
    stored: Vec<FieldSlot>,
    owner: Vec<FieldSlot>,
    via: Option<FieldSlot>,
}

/// Declares every formula field's value aspect, then every derived and
/// formula field's derived output.
pub(super) fn lower_formulas(
    entities: &'static [EntityDecl],
    layouts: &mut BTreeMap<TableId, EntityLayout>,
    mut builder: SchemaBuilder,
) -> Result<SchemaBuilder, Error> {
    let branch = || entities.iter().filter(|e| e.scope() == RowScope::Branch);
    for entity in branch() {
        let Some(layout) = layouts.get_mut(&entity.table()) else {
            continue;
        };
        for (index, field) in entity.field_decls().iter().enumerate() {
            if field.formula().is_some() {
                let aspect = aspect_id(entity.name(), "formula", index);
                layout.evaluated.insert(index, aspect);
                let policy = [field.shape().policy()];
                builder = builder.aspect(AspectDecl::fields(aspect, entity.table(), &policy));
            }
        }
    }
    for entity in branch() {
        let cells = Arc::new(row_cells(entities, entity, layouts)?);
        for (index, field) in entity.field_decls().iter().enumerate() {
            let cells = Arc::clone(&cells);
            if let Some(source) = field.derivation() {
                let formula = Formula::admit(entities, entity, index, source).map_err(|_| {
                    Error::unsupported(
                        field.name(),
                        "a derived field's expression admits at assembly",
                    )
                })?;
                let aspect = cells.values.get(index).map(|slot| slot.aspect);
                let aspect = aspect.ok_or(Error::unsupported(field.name(), "a declared field"))?;
                builder = builder.derived(DerivedDecl::tracked(aspect, move |reads, row| {
                    Ok(DerivedOutput::Inline(vec![evaluate(
                        reads, row, &formula, &cells,
                    )?]))
                }));
            } else if field.formula().is_some() {
                let aspect = cells.values.get(index).map(|slot| slot.aspect);
                let aspect = aspect.ok_or(Error::unsupported(field.name(), "a declared field"))?;
                builder = builder.derived(DerivedDecl::tracked(aspect, move |reads, row| {
                    let formula = written(reads, row, (entities, entity, index), &cells)?;
                    Ok(DerivedOutput::Inline(vec![evaluate(
                        reads, row, &formula, &cells,
                    )?]))
                }));
            }
        }
    }
    Ok(builder)
}

fn row_cells(
    entities: &[EntityDecl],
    entity: &EntityDecl,
    layouts: &BTreeMap<TableId, EntityLayout>,
) -> Result<RowCells, Error> {
    let layout_of = |table: TableId| {
        layouts
            .get(&table)
            .ok_or(worth_relational::Error::UnknownTable(table))
    };
    let values = |layout: &EntityLayout| {
        let evaluated = |(index, slot): (usize, &FieldSlot)| match layout.evaluated.get(&index) {
            Some(aspect) => FieldSlot {
                aspect: *aspect,
                members: None,
            },
            None => *slot,
        };
        layout
            .slots
            .iter()
            .enumerate()
            .map(evaluated)
            .collect::<Vec<_>>()
    };
    let layout = layout_of(entity.table())?;
    let (mut owner, mut via) = (Vec::new(), None);
    if let Some(class) = entity.disclosure_owner() {
        let decl = entities.iter().find(|e| e.name() == class.owner());
        if let Some(decl) = decl {
            owner = values(layout_of(decl.table())?);
        }
        via = layout.slots.get(class.via()).copied();
    }
    Ok(RowCells {
        values: values(layout),
        stored: layout.slots.clone(),
        owner,
        via,
    })
}

/// The value `slot` holds on `row`: one tracked read.
fn value(
    reads: &mut DerivedReads<'_, '_>,
    row: EntityId,
    slot: Option<&FieldSlot>,
) -> Result<Option<Value>, Unproduced> {
    let slot = slot.ok_or_else(|| Unproduced::refused("a formula read past the row's fields"))?;
    let cell = reads.get(row, slot.aspect)?;
    slot.value(cell.as_deref().unwrap_or_default())
        .map_err(refused)
}

/// `formula`'s value on `row`, reading exactly the cells it names.
fn evaluate(
    reads: &mut DerivedReads<'_, '_>,
    row: EntityId,
    formula: &Formula,
    cells: &RowCells,
) -> Result<Value, Unproduced> {
    let mut owner = None;
    let mut values = Vec::with_capacity(formula.reads().len());
    for read in formula.reads() {
        values.push(match *read {
            FormulaRead::Own(index) => value(reads, row, cells.values.get(index))?,
            FormulaRead::Owner(index) => {
                if owner.is_none() {
                    owner = Some(match value(reads, row, cells.via.as_ref())? {
                        Some(Value::Entity(owner)) => Some(owner),
                        _ => None,
                    });
                }
                match owner.flatten() {
                    Some(owner) => value(reads, owner, cells.owner.get(index))?,
                    None => None,
                }
            }
        });
    }
    formula.evaluate(&values).map_err(Unproduced::refused)
}

/// The formula stored in field `field` of `row`, admitted as it was when
/// written; each source it consults to rule out a cycle is a tracked read.
fn written(
    reads: &mut DerivedReads<'_, '_>,
    row: EntityId,
    (entities, entity, field): (&[EntityDecl], &EntityDecl, usize),
    cells: &RowCells,
) -> Result<Formula, Unproduced> {
    let mut failed = None;
    let admitted = admit_written(entities, entity, field, &mut |index| match value(
        reads,
        row,
        cells.stored.get(index),
    ) {
        Ok(Some(Value::Text(source))) => Some(source),
        Ok(_) => None,
        Err(error) => {
            failed.get_or_insert(error);
            None
        }
    });
    if let Some(error) = failed {
        return Err(error);
    }
    admitted.map_err(|error| {
        let name = entity.field_decls().get(field).map_or("", |f| f.name());
        Unproduced::refused(format!(
            "the formula of `{}.{name}`: {}",
            entity.name(),
            error.reason()
        ))
    })
}

fn refused(error: impl std::fmt::Display) -> Unproduced {
    Unproduced::refused(error.to_string())
}

/// Refuses a write of `layout`'s row from `before` to `after` that writes
/// a formula field a formula that does not admit over the row as written.
pub(crate) fn check_written(
    program: &ProgramDecl,
    layout: &EntityLayout,
    (before, after): (&[Option<Value>], &[Option<Value>]),
) -> Result<(), Error> {
    let written = |index: &usize| {
        let field = layout.fields.get(*index);
        field.is_some_and(|f| f.formula().is_some()) && before.get(*index) != after.get(*index)
    };
    let Some(entity) = program.entity(layout.name) else {
        return Ok(());
    };
    for index in (0..layout.fields.len()).filter(written) {
        let mut source = |index: usize| match after.get(index) {
            Some(Some(Value::Text(source))) => Some(Arc::clone(source)),
            _ => None,
        };
        let entities = program.parts().entities;
        admit_written(entities, entity, index, &mut source).map_err(|error| Error::Formula {
            entity: layout.name,
            field: layout.fields.get(index).map_or("", |f| f.name()),
            span: error.span(),
            reason: error.reason().into(),
        })?;
    }
    Ok(())
}
