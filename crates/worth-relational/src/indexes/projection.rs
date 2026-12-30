//! Resolve before and after from the same inputs for live prefixes and
//! region invalidation. Each source is read once per declared occurrence.
use super::box_of;
use crate::kernel::{index_source, IndexSource};
use crate::pages::Pages;
use crate::rows::StoredCell;
use crate::schema::{AspectDecl, DerivedOutput, Schema};
use crate::Error;
use std::sync::Arc;
use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

pub(crate) struct IndexImage {
    pub(crate) cell: Option<StoredCell>,
    /// Exact bounds distinguish postings that share a quantized grid box.
    pub(crate) area: Option<([f64; 3], [f64; 3])>,
}

/// A fixed output can be absent during preview or still reflect an earlier
/// wave. Use its declared sources even when the output itself is present.
pub(crate) fn index_images(
    schema: &Schema,
    index: &AspectDecl,
    id: EntityId,
    pages: [&Pages; 2],
    mut read: impl FnMut(SchemaAspectId) -> Result<[Option<StoredCell>; 2], Error>,
) -> Result<[IndexImage; 2], Error> {
    // A reduction posts its own stored cell. Its sources govern invalidation.
    let sources: &[_] = if index.group_slot().is_some() {
        &[]
    } else {
        index.index_sources()
    };
    let inputs = match index_source(index.id(), sources) {
        IndexSource::Direct(aspect) => {
            return Ok(read(aspect)?.map(|cell| IndexImage { cell, area: None }));
        }
        IndexSource::Fixed(inputs) => inputs,
    };
    let (decl, project) = schema
        .producer(index.id())
        .and_then(|(_, d)| Some((d, d.fixed.as_ref()?)))
        .ok_or(Error::Schema("missing index projection"))?;
    let mut sides = [
        Vec::with_capacity(inputs.len()),
        Vec::with_capacity(inputs.len()),
    ];
    for &source in inputs {
        for ((side, cell), pages) in sides.iter_mut().zip(read(source)?).zip(pages) {
            side.push(cell.map(|c| c.materialize(pages)).transpose()?);
        }
    }
    let image = |cells: Vec<Option<Arc<[Value]>>>| -> Result<_, Error> {
        let fields = cells.iter().map(Option::as_deref).collect::<Vec<_>>();
        let cell = match project(id, &fields).map_err(|_| decl.unindexed())? {
            DerivedOutput::Inline(values) => Some(StoredCell::from_values(values)?),
            DerivedOutput::Absent => None,
        };
        let area = box_of(index, fields.first().copied().flatten())?;
        Ok(IndexImage { cell, area })
    };
    let [before, after] = sides;
    Ok([image(before)?, image(after)?])
}
