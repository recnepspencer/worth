//! Derived and formula fields on the spine. A derived field's aspect is
//! the output of its declared expression; a formula field keeps its source
//! in its own aspect and its value in an output aspect beside it. Each is
//! settled in the commit that changes what it reads, in the spine's one
//! settlement pass, reading exactly the field aspects its formula names:
//! the row's, and its owner's through the field naming it. A value that
//! comes out equal stops there. A formula that no longer admits (a merge
//! may join two edits that close a cycle) refuses the commit, as does a
//! derived field that fails to evaluate; a formula field that fails to
//! evaluate (dividing by zero, say) settles absent, so its writer never
//! learns what it read by whether the commit lands.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{EntityId, TableId};
use worth_query_decl::lowering::EntityDecl;
use worth_query_decl::{
    lowering::admit_written, lowering::Formula, lowering::FormulaCause, lowering::FormulaRead,
    lowering::RowScope, ProgramDecl,
};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DerivedReads, ProducerDefect, ProducerLabel,
    ProducerStop, Refusal, SchemaBuilder, Unproduced,
};
use worth_value::Value;

use super::entity::FieldSlot;
use super::projection::codec;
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
    program: &ProgramDecl,
    layouts: &mut BTreeMap<TableId, EntityLayout>,
    mut builder: SchemaBuilder,
) -> Result<SchemaBuilder, Error> {
    let entities = program.parts().entities;
    let branch = || program.entities().filter(|e| e.scope() == RowScope::Branch);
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
            let label = ProducerLabel {
                producer: entity.name(),
                field: Some(field.name()),
            };
            let aspect = cells.values.get(index).map(|slot| slot.aspect);
            let aspect = aspect.ok_or(Error::unsupported(field.name(), "a declared field"));
            if let Some(formula) = program.derivation(entity.name(), index).cloned() {
                if let Some(layout) = layouts.get_mut(&entity.table()) {
                    layout.derivations.insert(index, formula.clone());
                }
                let inputs: Vec<_> = formula
                    .reads()
                    .iter()
                    .filter_map(|read| match *read {
                        FormulaRead::Own(i) => cells.values.get(i),
                        FormulaRead::Owner(i) => cells.owner.get(i),
                    })
                    .map(|slot| slot.aspect)
                    .collect();
                builder = builder.derived(
                    DerivedDecl::tracked(aspect?, move |reads, row| {
                        match settle(reads, row, &formula, &cells)? {
                            Ok(value) => Ok(DerivedOutput::Inline(vec![value])),
                            Err(cause) => Err(Unproduced::Refused(Refusal::encode(&cause)?)),
                        }
                    })
                    .labelled(label)
                    .formula(inputs),
                );
            } else if field.formula().is_some() {
                let inputs: Vec<_> = cells
                    .values
                    .iter()
                    .chain(&cells.owner)
                    .chain(&cells.via)
                    .map(|slot| slot.aspect)
                    .collect();
                builder = builder.derived(
                    DerivedDecl::tracked(aspect?, move |reads, row| {
                        let formula = written(reads, row, (entities, entity, index), &cells)?;
                        let value = settle(reads, row, &formula, &cells)?;
                        Ok(DerivedOutput::Inline(value.into_iter().collect()))
                    })
                    .labelled(label)
                    .editable_formula(inputs),
                );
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
pub(super) fn value(
    reads: &mut DerivedReads<'_, '_>,
    row: EntityId,
    slot: Option<&FieldSlot>,
) -> Result<Option<Value>, ProducerStop> {
    // Admission bound every read to a field of its row.
    let slot = slot.ok_or(ProducerDefect::Undeclared)?;
    let cell = reads.get(row, slot.aspect)?;
    Ok(slot
        .value(cell.as_deref().unwrap_or_default())
        .map_err(codec)?)
}

/// `formula`'s value over the operands `operand` reads, each once, in the
/// order it names them; `Ok(Err(cause))` when it fails to evaluate. The
/// commit's settlement and an attempt's own reads both evaluate here.
pub fn evaluate<E>(
    formula: &Formula,
    mut operand: impl FnMut(FormulaRead) -> Result<Option<Value>, E>,
) -> Result<Result<Value, FormulaCause>, E> {
    // Keep unary and binary operands on the stack. All reads still
    // precede evaluation, in the admitted order, even on a missing value.
    Ok(match formula.reads() {
        [a] => formula.evaluate(&[operand(*a)?]),
        [a, b] => formula.evaluate(&[operand(*a)?, operand(*b)?]),
        reads => {
            let values = reads
                .iter()
                .copied()
                .map(operand)
                .collect::<Result<Vec<_>, E>>()?;
            formula.evaluate(&values)
        }
    })
}

/// `formula`'s value on `row`, reading exactly the cells it names.
fn settle(
    reads: &mut DerivedReads<'_, '_>,
    row: EntityId,
    formula: &Formula,
    cells: &RowCells,
) -> Result<Result<Value, FormulaCause>, ProducerStop> {
    let mut owner = None;
    evaluate(formula, |read| match read {
        FormulaRead::Own(index) => value(reads, row, cells.values.get(index)),
        FormulaRead::Owner(index) => {
            if owner.is_none() {
                owner = Some(match value(reads, row, cells.via.as_ref())? {
                    Some(Value::Entity(owner)) => Some(owner),
                    _ => None,
                });
            }
            match owner.flatten() {
                Some(owner) => value(reads, owner, cells.owner.get(index)),
                None => Ok(None),
            }
        }
    })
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
        return Err(error.into());
    }
    admitted.or_else(|error| Err(Unproduced::Refused(Refusal::encode(&error.cause())?)))
}

/// The fields a write names: what its writer supplied, whatever the row
/// held, so nothing judged of it compares against a value the writer may
/// not read.
#[derive(Clone, Copy, Debug)]
pub struct Written(Selection);

#[derive(Clone, Copy, Debug)]
enum Selection {
    None,
    One(usize),
    Attachment(usize, worth_relational::StagedBlobId),
    All,
}

impl Written {
    pub const NONE: Self = Self(Selection::None);
    pub const ALL: Self = Self(Selection::All);

    pub fn one(layout: &EntityLayout, index: usize) -> Result<Self, Error> {
        layout.slot(index)?;
        Ok(Self(Selection::One(index)))
    }
    pub fn attachment(
        layout: &EntityLayout,
        index: usize,
        staged: worth_relational::StagedBlobId,
    ) -> Result<Self, Error> {
        layout.slot(index)?;
        Ok(Self(Selection::Attachment(index, staged)))
    }

    pub fn staged(
        self,
        layout: &EntityLayout,
    ) -> Result<Option<(worth_id::SchemaAspectId, worth_relational::StagedBlobId)>, Error> {
        if let Selection::Attachment(index, staged) = self.0 {
            return Ok(Some((layout.aspect_of(index)?, staged)));
        }
        Ok(None)
    }

    pub fn slot(self) -> Option<usize> {
        match self.0 {
            Selection::One(index) | Selection::Attachment(index, _) => Some(index),
            Selection::All | Selection::None => None,
        }
    }

    pub fn contains(self, field: usize) -> bool {
        matches!(self.0, Selection::All) || self.slot() == Some(field)
    }
}

/// Refuses a write of `layout`'s row to `after`, naming the fields
/// `written`, that writes a formula field a formula that does not admit
/// over the row as written. Another formula field's source takes part
/// only when the write names it or `revealed` gives it: its source when
/// the writer may read it as the row began, read only when a written
/// formula names it (a cold one too), and `None` when it is withheld. A
/// formula reading one the writer may not is refused alike, whatever that
/// one holds.
pub fn check_written<E: From<Error>>(
    program: &ProgramDecl,
    layout: &EntityLayout,
    (after, written): (&[Option<Value>], Written),
    revealed: &mut dyn FnMut(usize) -> Result<Option<Option<Arc<str>>>, E>,
) -> Result<(), E> {
    let written_formula = |index: &usize| {
        let field = layout.fields.get(*index);
        field.is_some_and(|f| f.formula().is_some()) && written.contains(*index)
    };
    let Some(entity) = program.entity(layout.name) else {
        return Ok(());
    };
    for index in (0..layout.fields.len()).filter(written_formula) {
        let (mut failed, mut withheld) = (None, false);
        let mut source = |other: usize| {
            if written.contains(other) {
                return match after.get(other) {
                    Some(Some(Value::Text(source))) => Some(Arc::clone(source)),
                    _ => None,
                };
            }
            let seen = revealed(other).unwrap_or_else(|error| {
                failed = Some(error);
                None
            });
            withheld |= seen.is_none();
            seen.flatten()
        };
        let admitted = admit_written(program.parts().entities, entity, index, &mut source);
        if let Some(error) = failed {
            return Err(error);
        }
        let (span, reason) = match admitted {
            Err(error) => (error.span(), error.reason().into()),
            Ok(_) if withheld => (
                None,
                "a formula reads no formula field withheld from its writer".into(),
            ),
            Ok(_) => continue,
        };
        let field = layout.fields.get(index).map_or("", |f| f.name());
        return Err(Error::Formula {
            entity: layout.name,
            field,
            span,
            reason,
        }
        .into());
    }
    Ok(())
}
