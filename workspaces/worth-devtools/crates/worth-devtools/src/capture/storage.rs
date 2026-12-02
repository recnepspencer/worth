//! The Storage tab: where the Home lives, its media and retained storage,
//! frontier pins, and a cursor-paged view of the performed publication
//! journal. The journal names every branch, so only whole-product readers
//! page it.
use std::num::NonZeroUsize;
use std::path::PathBuf;

use worth_query_host::facade::branches::CommitId;
use worth_query_host::facade::diagnostics::HomeStorageHealth;
use worth_query_host::facade::world_management::RuntimeWorldPublicationCursor;
use worth_query_host::{Home, InstallableProgram, Session};

use crate::state::Selection;

const JOURNAL_PAGE: NonZeroUsize = NonZeroUsize::new(20).unwrap();

#[derive(Clone, Debug)]
pub struct StorageView {
    /// The backing directory; `None` for a Memory Home.
    pub location: Option<PathBuf>,
    pub health: Result<HomeStorageHealth, String>,
    /// The journal page shown, or `None` when withheld.
    pub journal: Option<Result<JournalView, String>>,
}

#[derive(Clone, Debug)]
pub struct JournalView {
    /// 1-based number of the shown page.
    pub page_number: usize,
    pub rows: Vec<JournalRow>,
    pub next: Option<RuntimeWorldPublicationCursor>,
    pub examined: usize,
    pub pending: bool,
}

#[derive(Clone, Debug)]
pub struct JournalRow {
    pub commit: CommitId,
    pub generation: u64,
    pub branch: String,
    pub incarnation: u64,
}

pub(crate) fn capture<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
    selection: &Selection,
    whole_product: bool,
) -> StorageView {
    let diagnostics = home.diagnostics();
    StorageView {
        location: diagnostics.directory_path().map(PathBuf::from),
        health: diagnostics.storage_health().map_err(|denial| format!("{denial:?}")),
        journal: whole_product.then(|| journal(home, session, selection)),
    }
}

fn journal<P: InstallableProgram>(
    home: &Home<P>,
    session: &Session<'_, P>,
    selection: &Selection,
) -> Result<JournalView, String> {
    let page = home
        .streams()
        .performed_publication_page(session, selection.journal.last(), JOURNAL_PAGE)
        .map_err(|denial| format!("{denial:?}"))?;
    let rows = page
        .rows()
        .iter()
        .map(|row| JournalRow {
            commit: *row.commit().identity(),
            generation: row.commit().generation(),
            branch: row.product_branch().name().as_str().to_owned(),
            incarnation: row.product_incarnation().ordinal(),
        })
        .collect();
    Ok(JournalView {
        page_number: selection.journal.len() + 1,
        rows,
        next: page.next_after().cloned(),
        examined: page.examined(),
        pending: page.pending(),
    })
}
