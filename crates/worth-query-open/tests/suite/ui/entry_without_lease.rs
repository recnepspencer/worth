mod store {
    pub struct Cached;
}
#[path = "../../../../worth-query-runtime/src/memo/entry.rs"]
mod entry;
fn main() {
    let _ = entry::Entry { output: std::sync::Arc::new(store::Cached), used: 0 };
}
