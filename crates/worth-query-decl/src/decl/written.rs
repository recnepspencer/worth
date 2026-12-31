//! A formula as written to a row: admitted over the row's other formula
//! sources, so a write closing a cycle through formula fields is refused,
//! as is a settlement whose merged sources would close one.

use std::sync::Arc;

use super::formula::{Formula, FormulaRefusal};
use super::EntityDecl;
use crate::row::FieldDecl;

/// Admits the formula written to formula field `field` of a row whose
/// formula fields hold the sources `source_of` gives: refused when it does
/// not admit, or reads its own value through other formula fields. A
/// formula that cannot be read takes no part in a cycle; its own write
/// refuses it.
pub fn admit_written(
    entities: &[EntityDecl],
    entity: &EntityDecl,
    field: usize,
    source_of: &mut dyn FnMut(usize) -> Option<Arc<str>>,
) -> Result<Formula, FormulaRefusal> {
    let fields = entity.field_decls();
    let mut admitted = |index: usize| -> Result<Option<Formula>, FormulaRefusal> {
        if fields.get(index).and_then(FieldDecl::formula).is_none() {
            return Ok(None);
        }
        let source = source_of(index)
            .ok_or_else(|| FormulaRefusal::whole("a formula field holds its source"))?;
        Formula::admit(entities, entity, index, &source).map(Some)
    };
    let formula = admitted(field)?.ok_or_else(|| FormulaRefusal::whole("not a formula field"))?;
    let own: Vec<usize> = formula.own_reads().collect();
    let cycle = reads_itself(field, |index| {
        Ok::<_, FormulaRefusal>(match index == field {
            true => Some(own.clone()),
            false => admitted(index)
                .ok()
                .flatten()
                .map(|f| f.own_reads().collect()),
        })
    })?;
    if cycle {
        let name = fields.get(field).map_or("", FieldDecl::name);
        return Err(FormulaRefusal::cycle(format!(
            "a cycle: the formula of `{name}` reads its own value through other formulas"
        )));
    }
    Ok(formula)
}

/// Whether, following the own-row reads `reads_of` names for each derived
/// or formula field (`None` for a stored one), field `start` reads itself.
pub fn reads_itself<E>(
    start: usize,
    mut reads_of: impl FnMut(usize) -> Result<Option<Vec<usize>>, E>,
) -> Result<bool, E> {
    let (mut pending, mut seen) = (vec![start], Vec::new());
    while let Some(field) = pending.pop() {
        for read in reads_of(field)?.unwrap_or_default() {
            if read == start {
                return Ok(true);
            }
            if !seen.contains(&read) {
                seen.push(read);
                pending.push(read);
            }
        }
    }
    Ok(false)
}
