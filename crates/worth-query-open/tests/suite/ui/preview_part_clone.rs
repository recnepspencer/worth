mod parts;
use parts::{App, Model};
use worth_query_host::PreviewSnapshot;

fn copy(preview: &PreviewSnapshot<'_, App>) {
    let _ = preview.part::<Model>().clone();
}

fn main() {}
