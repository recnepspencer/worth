//! The CAD unblock gate for large geometry, driven through the consumer
//! facades alone (`worth-query-decl`, `worth-query-host`): a producer
//! derives a 19.47 MiB three-lumen sweep and a 25.8 MiB 34-slot wrap cut as
//! ordinary typed outputs, with no storage annotation anywhere, and every
//! transition a CAD home makes reads them back bit for bit.
//!
//! - [`transitions`]: cold reopen, a fork and three-way merge of a
//!   sibling part, undo and redo, checkpoints, and a deleted part's solid
//!   reclaimed to its last chunk.
//! - [`shipping`]: a backup inspected and restored, a continuous archive
//!   verified and restored, and a replica fed a base and tail past 45 MiB.
//! - [`bounds`]: a solid commit logs under 4 KiB and dirties the pages a
//!   twin home deriving 64 B shells dirties, with a leaf and a derived
//!   delta of headroom; the court's `solid_page_spans` bounds each body
//!   such a commit's checkpoint adds at two pages, read from the page graph.
//! - [`twins`]: S8, a reader refused a sensitive field answers alike
//!   whether the field is 64 B in place or 25.8 MiB outside its row.
//! - [`assembly`]: 300 parts in one atomic commit.
//! - [`scaling`]: a small read and commit cost the same beside ten times
//!   the spilled meshes, and beside ten times the rows a cold read's path
//!   grows with the rows alone.
//! - [`cost`]: release gates, 200 MiB against 2 GiB of spilled meshes and
//!   the closeout ceiling run.

mod assembly;
mod bounds;
mod cost;
pub(super) mod program;
mod scaling;
mod shipping;
mod transitions;
mod twins;
