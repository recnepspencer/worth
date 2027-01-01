mod parts;
use parts::{App, Assembly, Edit, Model};
use worth_query_host::{Session};

fn keep(session: &Session<App>) {
    let _ = session.preview(
        Edit {},
        |(), preview| Ok(preview.part::<Assembly>().part::<Model>()),
    );
}

fn main() {}
