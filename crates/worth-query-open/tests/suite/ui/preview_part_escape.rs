mod parts;
use parts::{App, Assembly, Edit, Model};
use worth_query_host::{Run, Session};

fn keep(session: &Session<App>) {
    let _ = session.preview(
        Run::fresh(Edit {}),
        |(), preview| Ok(preview.part::<Assembly>().part::<Model>()),
    );
}

fn main() {}
