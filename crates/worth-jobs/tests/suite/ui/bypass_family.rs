#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::{Answer, Attach, Desk, Page};
use worth_query_decl::EntityRef;
use worth_query_host::{Draft, StagedBlobId};

fn bypass(d: &mut Draft<'_, Desk, Attach>, id: EntityRef<Page>, row: Page, ticket: StagedBlobId) {
    let _ = d.attach_blob(id, Page::BODY, ticket);
    let _ = d.insert_class_child_keyed(row.owner, &[0], row);
    let _ = worth_jobs::PackedPart(());
}

fn forge(d: &mut Draft<'_, Desk, Attach>, id: EntityRef<Answer>, row: Answer) {
    let _ = d.insert(row);
    let _ = d.set(id, Answer::ACTIVE, true);
}

fn main() {}
