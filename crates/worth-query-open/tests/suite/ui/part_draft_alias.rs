mod parts;
use parts::{App, Edit, Model};
use worth_query_host::Draft;

fn overlap(parent: &mut Draft<'_, App, Edit>) {
    let mut child = parent.part::<Model>();
    parent.summary("parent");
    child.summary("child");
}

fn main() {}
