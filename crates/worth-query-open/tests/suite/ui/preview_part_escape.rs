mod parts;
use parts::{App, Assembly, Edit, Model};
use worth_query_host::Session;

fn keep(session: &Session<App>) {
    let _ = session.preview_act::<Edit, _, _>(
        session.principal(),
        None,
        |_| Ok(()),
        |(), preview| Ok(preview.part::<Assembly>().part::<Model>()),
    );
}

fn main() {}
