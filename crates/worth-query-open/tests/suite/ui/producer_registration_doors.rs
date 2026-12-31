#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;

use worth_query_open::HomeBuilder;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "tasks.demand", question = worth_query_decl::EntityRef<Task>, output = i64, reads(Task::COST))]
pub struct Demand;

fn scalar_door(builder: HomeBuilder<Jobs>) {
    let _ = builder.bind_producer::<Lines>(|_, _| Ok(()));
}

fn rows_door(builder: HomeBuilder<Jobs>) {
    let _ = builder.bind_row_producer::<Cost>(|_, _, _| Ok(0));
}

fn demand_door(builder: HomeBuilder<Jobs>) {
    let _ = builder.bind_producer::<Demand>(|_, _| Ok(0));
}

fn repeated_subject(builder: HomeBuilder<Jobs>) {
    let _ = builder.bind_producer::<Cost, Task>(|_, _| Ok(0));
}

fn stage_number(builder: HomeBuilder<Jobs>) {
    let _ = builder.produce_terminal_rows::<Lines>(3, |_, _, _| Ok(()));
}

fn main() {}
