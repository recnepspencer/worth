//! Rows in the order an ordered index lists them. The scan stops at its
//! limit, so a page costs what it shows, not what the index holds.

use std::ops::Bound;

use worth_authz::{Disclosure, RowRef};
use worth_exec::{ChargedBytes, Work};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::KeyRange;

use super::fields::Selection;
use super::lookup::DisclosedLookup;
use super::{DisclosedFields, ReadView};
use crate::indexes::{entity_bounds, IndexedEntry};
use crate::regions::Lane;
use crate::rows::{RowCursor, PRESENCE};
use crate::Error;

/// Which rows of an ordered index a scan lists, and what it reads of each.
#[derive(Clone, Debug)]
// v2-guard: plain-data
pub struct OrderedScan<'a> {
    /// The indexed aspect.
    pub index: SchemaAspectId,
    /// The keys to list, ascending and disjoint.
    pub ranges: &'a [KeyRange],
    /// Greatest key first. Rows alike under the key stay in entity order.
    pub reverse: bool,
    /// List only what follows this key and entity.
    pub after: Option<(Vec<u8>, EntityId)>,
    /// Stop after this many visible rows.
    pub limit: Option<usize>,
    pub aspects: &'a [SchemaAspectId],
    /// What each visible row costs beside its one unit of work.
    pub bytes: ChargedBytes,
}

/// The visible rows a scan listed, in its order.
#[derive(Debug)]
pub struct OrderedRows {
    rows: Vec<DisclosedFields>,
    read: Vec<KeyRange>,
    next: Option<(Vec<u8>, EntityId)>,
}

impl OrderedRows {
    pub fn into_rows(self) -> Vec<DisclosedFields> {
        self.rows
    }

    /// The keys that decide every row listed up to the end of this scan,
    /// from the start of its ranges: a head that lists the same visible
    /// rows there answers the same.
    pub fn read(&self) -> &[KeyRange] {
        &self.read
    }

    /// Where the next scan resumes, when this one stopped at its limit.
    pub fn next(&self) -> Option<&(Vec<u8>, EntityId)> {
        self.next.as_ref()
    }
}

impl ReadView {
    /// The visible rows `scan` lists. `None` when the index keys a field
    /// some audience may not observe: which rows it lists could tell of a
    /// withheld value. Hidden rows spend none of the limit or the budget.
    pub fn scan_ordered(
        &self,
        scan: &OrderedScan<'_>,
        work: &Work,
    ) -> Result<Option<OrderedRows>, Error> {
        if !Self::narrows(&self.shape(scan.index)?, &(0..1)) {
            return Ok(None);
        }
        let selection = self.selection(scan.aspects)?;
        self.disclose(|disclosure| {
            let mut page = Page {
                view: self,
                disclosure,
                selection: &selection,
                scan,
                work,
                bundles: RowCursor::new(self.rows()),
                candidates: 0,
                rows: Vec::new(),
                next: None,
            };
            let mut read = Vec::new();
            let count = scan.ranges.len();
            for step in 0..count {
                let at = if scan.reverse { count - 1 - step } else { step };
                let Some(range) = scan.ranges.get(at) else {
                    break;
                };
                read.push(range.clone());
                page.list(range)?;
                if let (Some((key, _)), Some(last)) = (&page.next, read.last_mut()) {
                    last.contract(scan.reverse, key.clone());
                    break;
                }
            }
            self.note_projected(page.candidates, page.rows.len());
            self.note_fields(page.rows.len(), scan.aspects.len());
            Ok(Some(OrderedRows {
                rows: page.rows,
                read,
                next: page.next,
            }))
        })
    }
}

/// One scan under way.
struct Page<'p, 'd> {
    view: &'p ReadView,
    disclosure: &'p Disclosure<'d>,
    selection: &'p Selection<'p>,
    scan: &'p OrderedScan<'p>,
    work: &'p Work,
    bundles: RowCursor<'p>,
    candidates: usize,
    rows: Vec<DisclosedFields>,
    /// The entry the limit was reached at.
    next: Option<IndexedEntry>,
}

impl Page<'_, '_> {
    /// Lists `range`, or what of it follows the scan's resumption point.
    fn list(&mut self, range: &KeyRange) -> Result<(), Error> {
        let (mut low, mut high) = range.entries(entity_bounds());
        let after = self.scan.after.clone();
        let resumed = after.filter(|(key, _)| range.contains(key));
        if let (None, Some((key, _))) = (&resumed, &self.scan.after) {
            let (least, greatest) = range.envelope();
            let passed = match self.scan.reverse {
                false => least < *key,
                true => greatest.is_none_or(|greatest| greatest > *key),
            };
            if passed {
                return Ok(());
            }
        }
        if !self.scan.reverse {
            if let Some(after) = resumed {
                low = Bound::Excluded(after);
            }
            return self.forward((low, high));
        }
        if let Some((key, entity)) = resumed {
            self.forward(run(&key, Some(entity)))?;
            high = Bound::Excluded((key, entity_bounds().0));
        }
        // The greatest key left, then its rows in entity order.
        while self.next.is_none() {
            let mut greatest = None;
            self.view.indexes().ordered_entries(
                &self.view.schema,
                Lane::Global(self.scan.index),
                (low.clone(), high),
                true,
                |(key, _)| {
                    greatest = Some(key.clone());
                    Ok(false)
                },
            )?;
            let Some(key) = greatest else {
                break;
            };
            self.forward(run(&key, None))?;
            high = Bound::Excluded((key, entity_bounds().0));
        }
        Ok(())
    }

    fn forward(&mut self, entries: Entries) -> Result<(), Error> {
        if self.scan.limit == Some(self.rows.len()) {
            return Ok(());
        }
        let (view, index) = (self.view, Lane::Global(self.scan.index));
        view.indexes()
            .ordered_entries(&view.schema, index, entries, false, |entry| {
                self.take(entry)?;
                Ok(self.next.is_none())
            })
    }

    /// Adds the row `entry` lists when the audience sees it.
    fn take(&mut self, entry: &IndexedEntry) -> Result<(), Error> {
        self.candidates += 1;
        let located = self.view.locate_in(entry.1, self.disclosure)?;
        let DisclosedLookup::Visible(at) = located else {
            return Ok(());
        };
        // Refusal is observable, so only a visible row may spend.
        self.work.charge(1, self.scan.bytes)?;
        let row: RowRef = at.row();
        let bundle = self.bundles.bundle(at.key(PRESENCE))?;
        let pages = self.view.rows().pages();
        let fields = (self.selection).read(pages, self.disclosure, row, bundle.as_deref(), None)?;
        self.rows.push(fields);
        if self.scan.limit == Some(self.rows.len()) {
            self.next = Some(entry.clone());
        }
        Ok(())
    }
}

type Entries = (Bound<IndexedEntry>, Bound<IndexedEntry>);

/// The entries of `key`, after `entity` when given.
fn run(key: &[u8], entity: Option<EntityId>) -> Entries {
    let (least, greatest) = entity_bounds();
    let low = match entity {
        Some(entity) => Bound::Excluded((key.to_vec(), entity)),
        None => Bound::Included((key.to_vec(), least)),
    };
    (low, Bound::Included((key.to_vec(), greatest)))
}
