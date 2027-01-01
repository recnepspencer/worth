mod parts;
use parts::{App, Model};
use worth_query_host::WorldRead;

fn copy(preview: &WorldRead<'_, App>) {
    let _ = preview.part::<Model>().clone();
}

fn main() {}
