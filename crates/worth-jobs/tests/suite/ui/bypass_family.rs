//! An application writes neither an answer's row nor any part of it, and
//! cannot name the permit that does.
#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::{Answer, Ask, Desk, Page};
use worth_query_decl::EntityRef;
use worth_query_host::{Draft, StagedBlobId};

fn bypass(d: &mut Draft<'_, Desk, Ask>, id: EntityRef<Page>, row: Page, ticket: StagedBlobId) {
    let _ = d.attach_blob(id, Page::BODY, ticket);
    let _ = d.insert(row);
    let _ = worth_jobs::JobAnswered(());
}

fn forge(d: &mut Draft<'_, Desk, Ask>, row: Answer) {
    let _ = d.insert(row);
}

fn main() {}
