//! Operations over disclosed rows: filters, ordering, keyset pages,
//! aggregates and the release fence. Each reads rows only after disclosure,
//! so hidden rows and withheld fields cannot influence its result.

mod aggregate;
mod fence;
mod filter;
mod order;
mod page;

pub use aggregate::{Aggregate, AggregateValue};
pub use fence::{ReleaseFence, RowChange};
pub use filter::RowFilter;
pub use order::{RowOrder, SortDirection, SortKey};
pub use page::{Page, PageCursor};
