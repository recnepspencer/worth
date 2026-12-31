#[path = "../compile_fences/checks.rs"]
mod checks;
use checks::*;
use worth_query_open::HomeBuilder;

fn another_type(builder: HomeBuilder<Bins>) {
    let _ = builder.bind_producer::<Weight>(|_, _| Err(CountReason::Short { by: 1 }.into()));
}

fn text(builder: HomeBuilder<Bins>) {
    let _ = builder.bind_producer::<Weight>(|_, _| Err("not weighed".to_owned().into()));
}

fn main() {}
