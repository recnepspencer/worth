//! Observe actual scoped recipe edits during a synchronous court operation.
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScopedRecipeEdits {
    pub inserted: usize,
    pub removed: usize,
    pub settled: usize,
}

thread_local! { static EDITS: Cell<Option<ScopedRecipeEdits>> = const { Cell::new(None) }; }

struct Restore(Option<ScopedRecipeEdits>);

impl Drop for Restore {
    fn drop(&mut self) {
        EDITS.set(self.0);
    }
}

pub fn observe_scoped_recipe_edits_for_test<T>(run: impl FnOnce() -> T) -> (T, ScopedRecipeEdits) {
    let _restore = Restore(EDITS.replace(Some(ScopedRecipeEdits::default())));
    let result = run();
    (
        result,
        EDITS.get().expect("active scoped recipe edit recorder"),
    )
}

pub(super) fn record(update: impl FnOnce(&mut ScopedRecipeEdits)) {
    EDITS.with(|slot| {
        if let Some(mut edits) = slot.get() {
            update(&mut edits);
            slot.set(Some(edits));
        }
    });
}
