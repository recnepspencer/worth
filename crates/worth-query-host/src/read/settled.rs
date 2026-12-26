//! Hits and coverage are disclosed and released under one fence.
use super::{PinnedSnapshot, PreviewSnapshot};
use crate::{
    disclose::{candidates, decode},
    schema::{aspect_id, Predicate},
    DisclosedEntity, Error, IndexProbe,
};
use worth_query_decl::{
    Declares, Disclosed, FieldRef, FieldType, Index, SettledRef, WorthIndex, WorthSettledRow,
};
use worth_value::Value;

use crate::schema::UndecidedReason;
#[derive(Debug, Clone, Eq, PartialEq)]
// v2-guard: plain-data
pub struct Gap {
    pub producer: &'static str,
    pub key: Vec<u8>,
    pub reason: UndecidedReason,
}

pub struct SettledView<R: WorthSettledRow> {
    id: SettledRef<R>,
    pub(crate) row: DisclosedEntity<R>,
}
impl<R: WorthSettledRow> SettledView<R> {
    pub fn id(&self) -> SettledRef<R> {
        self.id
    }
    pub fn decode(&self) -> Result<R, Error> {
        self.row.decode()
    }
    pub fn value<T: FieldType, const I: u16>(
        &self,
        field: FieldRef<R, T, I>,
    ) -> Result<Disclosed<T>, Error> {
        self.row.value(field)
    }
}
/// Disclosed hits together with every visible gap in the requested partition.
/// Even an empty spatial result can have gaps.
#[must_use]
pub struct SettledPage<R: WorthSettledRow> {
    pub(crate) rows: Vec<SettledView<R>>,
    pub(crate) gaps: Vec<Gap>,
}
pub struct Incomplete<R: WorthSettledRow>(SettledPage<R>);
impl<R: WorthSettledRow> std::fmt::Debug for Incomplete<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Incomplete").field(&self.0.gaps).finish()
    }
}
impl<R: WorthSettledRow> Incomplete<R> {
    pub fn gaps(&self) -> &[Gap] {
        &self.0.gaps
    }
    pub fn into_parts(self) -> (Vec<SettledView<R>>, Vec<Gap>) {
        self.0.into_parts()
    }
}
impl<R: WorthSettledRow> SettledPage<R> {
    /// Only a complete partition can certify that the hits are exhaustive.
    pub fn complete(self) -> Result<Vec<SettledView<R>>, Incomplete<R>> {
        if self.gaps.is_empty() {
            Ok(self.rows)
        } else {
            Err(Incomplete(self))
        }
    }
    pub fn into_parts(self) -> (Vec<SettledView<R>>, Vec<Gap>) {
        (self.rows, self.gaps)
    }
}

fn corrupt() -> Error {
    worth_relational::Error::Corrupt("settled path status").into()
}
fn gap(producer: &'static str, row: &worth_authz::DisclosedRow) -> Result<Gap, Error> {
    let Some(Value::Bytes(key)) = row.field(0).and_then(|f| f.value()) else {
        return Err(corrupt());
    };
    let Some(Value::Text(reason)) = row.field(1).and_then(|f| f.value()) else {
        return Err(corrupt());
    };
    let reason = UndecidedReason::decode(reason).ok_or_else(corrupt)?;
    Ok(Gap {
        producer,
        key: key.as_bytes().to_vec(),
        reason,
    })
}

impl<P> PinnedSnapshot<P> {
    pub fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        let pin = self.pinned();
        let name = I::INDEX.name();
        let index = pin.core.lowered.index(name)?;
        let layout = pin.core.lowered.layout(index.table)?;
        let path = pin
            .core
            .program
            .parts()
            .path_producers
            .iter()
            .find(|p| p.row == I::On::SETTLED && p.row.layout().table() == index.table)
            .ok_or(Error::Undeclared { name })?;
        let predicate = Predicate::new(name, index.plan, probe)?;
        let IndexProbe::OverlapsIn(key, _) = probe else {
            return Err(Error::unsupported(
                name,
                "path coverage requires a partition",
            ));
        };
        let root = usize::from(path.row.partition());
        if predicate.window.as_ref().and_then(|w| w.partition) != Some(root) {
            return Err(Error::unsupported(
                name,
                "path coverage is partitioned by root",
            ));
        }
        let partition = layout.aspect_of(root)?;
        let fields = layout.field_aspects();
        let every: Vec<_> = (0..layout.slots.len()).collect();
        pin.read(|view| {
            let mut rows = Vec::new();
            let hits = candidates(view, &predicate, &fields)?;
            for (row, slots) in decode((layout, &every), hits)? {
                let row = DisclosedEntity::new(row.entity(), slots);
                if row.matches(&predicate) {
                    let disclosed = view.get(row.entity(), partition)?.ok_or_else(corrupt)?;
                    rows.push(SettledView {
                        id: SettledRef::disclosed(&disclosed)?,
                        row,
                    });
                }
            }
            let gaps = coverage(view, path.name(), Some(key))?;
            Ok(SettledPage { rows, gaps })
        })
    }
}

impl<P> PreviewSnapshot<'_, P> {
    pub fn settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: &IndexProbe,
    ) -> Result<SettledPage<I::On>, Error>
    where
        P: Declares<Index, I>,
    {
        self.settled.settled::<I>(probe)
    }
}

pub(super) fn coverage(
    view: &worth_relational::ReadView,
    name: &'static str,
    key: Option<&Value>,
) -> Result<Vec<Gap>, Error> {
    let mut gaps = Vec::new();
    let aspect = aspect_id(name, "gap", 0);
    let ids = match key {
        Some(key) => view.ordered(aspect, 0, key.clone()..=key.clone())?,
        None => view.ordered(aspect, 0, ..)?,
    };
    for id in ids {
        let status = view
            .get(id, aspect_id(name, "status", 0))?
            .ok_or_else(corrupt)?;
        gaps.push(gap(name, &status)?);
    }
    gaps.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(gaps)
}
