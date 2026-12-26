//! What one call of a query was planned to read: the bound a live query is
//! routed by, and the index or scan a page reads through.

use std::ops::Bound;

use worth_authz::SortDirection;
use worth_value::Value;

/// One end of a range of a field's values, and the other.
pub type ValueRange = (Bound<Value>, Bound<Value>);

/// How far one bound narrows a query, narrowest first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Narrowing {
    /// A box within one partition of its index.
    Partitioned,
    /// One value of a field, or each of a set.
    Points,
    Box,
    /// A range closed on both sides.
    Closed,
    /// A range open on one side.
    Open,
    /// Every row, in the order the query wants them.
    Listed,
}

/// The rows a query may admit, by what one of its bounds requires.
#[derive(Clone, Debug, PartialEq)]
pub enum QueryBound {
    /// Rows whose box `field` overlaps `window`, in the partition with value
    /// `partition` of the index partitioned by a field, when one is fixed.
    Area {
        field: usize,
        partition: Option<(usize, Option<Value>)>,
        window: Value,
    },
    /// Rows whose `field` lies in one of `ranges`, ascending and disjoint.
    Keys {
        field: usize,
        ranges: Vec<ValueRange>,
    },
}

/// The part of a query's order an ordered index already lists its rows in.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListedOrder {
    pub(super) direction: SortDirection,
    pub(super) keys: Vec<usize>,
    pub(super) exact: bool,
}

impl ListedOrder {
    /// The direction the index is read in.
    pub fn direction(&self) -> SortDirection {
        self.direction
    }

    /// The positions, among the query's sort keys, of those the entries
    /// are listed by after the prefix. A sort key fixed to one value is in
    /// none: it orders nothing.
    pub fn keys(&self) -> &[usize] {
        &self.keys
    }

    /// Whether the listing is the query's whole order, rows alike under it
    /// by entity. Otherwise rows alike under the listed keys still need
    /// sorting among themselves.
    pub fn is_exact(&self) -> bool {
        self.exact
    }
}

/// Reading one ordered index: the rows whose leading key fields hold
/// `prefix` and whose next one lies in one of `ranges`.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexListing {
    pub(super) index: &'static str,
    pub(super) whole: bool,
    pub(super) prefix: Vec<Value>,
    pub(super) ranges: Option<Vec<ValueRange>>,
    pub(super) order: Option<ListedOrder>,
}

impl IndexListing {
    /// Whether the entries are of every key field, not only the leading one.
    pub fn is_whole_key(&self) -> bool {
        self.whole
    }

    /// The values the leading key fields are fixed to.
    pub fn prefix(&self) -> &[Value] {
        &self.prefix
    }

    /// The ranges of the key field after the prefix, ascending and disjoint;
    /// `None` when nothing bounds it.
    pub fn ranges(&self) -> Option<&[ValueRange]> {
        self.ranges.as_deref()
    }

    /// The part of the query's order the entries are listed in.
    pub fn order(&self) -> Option<&ListedOrder> {
        self.order.as_ref()
    }
}

/// Where a call reads its candidate rows.
#[derive(Clone, Debug, PartialEq)]
pub enum QuerySource {
    /// The spatial index answering the call's box.
    Spatial {
        index: &'static str,
        partition: Option<Value>,
        window: Value,
    },
    Ordered {
        index: &'static str,
        listing: IndexListing,
    },
    /// Every row of the entity.
    Scan,
}

/// What one call of a query was planned to do.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryAccess {
    pub(super) route: Option<QueryBound>,
    pub(super) source: QuerySource,
    pub(super) narrows: bool,
}

impl QueryAccess {
    /// The narrowest bound on the rows the call may admit, with or without
    /// an index to answer it.
    pub fn route(&self) -> Option<&QueryBound> {
        self.route.as_ref()
    }

    pub fn source(&self) -> &QuerySource {
        &self.source
    }

    /// Whether an index narrows the rows read, rather than only listing
    /// every row in order.
    pub fn narrows(&self) -> bool {
        self.narrows
    }
}
