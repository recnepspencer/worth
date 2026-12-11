//! Post-disclosure `where` filters: a predicate over the disclosed values of
//! the fields it reads.

use std::fmt;
use std::sync::Arc;

use worth_value::Value;

use crate::disclosure::{DisclosedField, DisclosedRow};
use crate::rebac::Comparison;
use crate::Error;

/// A filter's predicate: the values of the fields it reads, in read order.
type Predicate = dyn Fn(&[&Value]) -> Result<bool, Error> + Send + Sync;

/// A boolean predicate over the disclosed fields of a row.
///
/// The filter names the fields its predicate reads, and the predicate is
/// handed only their stored values. It sees rows only after disclosure, and
/// a row any of whose read fields is not a plain disclosed value (withheld,
/// shown only as a sealed secret's summary, or released only as an envelope
/// to open) never matches, without the predicate being called. So whether a
/// row matches depends only on what the audience observes of it, whatever
/// the predicate does. The expression language lowers into this seam from
/// `worth-query-decl`.
#[derive(Clone)]
pub struct RowFilter {
    reads: Arc<[usize]>,
    predicate: Arc<Predicate>,
}

impl RowFilter {
    /// A filter whose `predicate` reads the fields `reads`, receiving their
    /// values in that order.
    pub fn new(
        reads: impl IntoIterator<Item = usize>,
        predicate: impl Fn(&[&Value]) -> Result<bool, Error> + Send + Sync + 'static,
    ) -> Self {
        Self {
            reads: reads.into_iter().collect(),
            predicate: Arc::new(predicate),
        }
    }

    /// The fields the predicate reads, in the order it receives them.
    pub fn reads(&self) -> &[usize] {
        &self.reads
    }

    /// Whether `row` matches. A row that does not disclose a plain value for
    /// every read field does not, and the predicate never sees it.
    pub fn matches(&self, row: &DisclosedRow) -> Result<bool, Error> {
        self.matches_fields(|field| row.field(field))
    }

    /// Whether the row whose disclosed fields `field` reads matches (`None`
    /// for a field it holds nothing in, which never matches): the same
    /// verdict as [`RowFilter::matches`] for a row read field by field.
    pub fn matches_fields<'f>(
        &self,
        field: impl Fn(usize) -> Option<&'f DisclosedField>,
    ) -> Result<bool, Error> {
        let mut values = Vec::with_capacity(self.reads.len());
        for &read in self.reads.iter() {
            let Some(DisclosedField::Value(value)) = field(read) else {
                return Ok(false);
            };
            values.push(value);
        }
        (self.predicate)(&values)
    }

    /// The rows of `rows` that match, in their order.
    pub fn retain(&self, rows: Vec<DisclosedRow>) -> Result<Vec<DisclosedRow>, Error> {
        let mut kept = Vec::with_capacity(rows.len());
        for row in rows {
            if self.matches(&row)? {
                kept.push(row);
            }
        }
        Ok(kept)
    }
}

impl fmt::Debug for RowFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RowFilter")
            .field("reads", &self.reads)
            .finish_non_exhaustive()
    }
}

impl Comparison {
    /// Whether a disclosed `field` compares with `operand` as asked. A field
    /// the audience does not see as a plain value never does, so a
    /// comparison cannot probe a hidden value.
    pub fn admits(self, field: Option<&DisclosedField>, operand: &Value) -> bool {
        let Some(DisclosedField::Value(stored)) = field else {
            return false;
        };
        self.holds(stored, operand)
    }
}
