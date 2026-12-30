use worth_query_decl::worth_part;

pub struct Notice;

worth_part! { pub struct First; effects: [Notice] }
worth_part! { pub struct Second; effects: [Notice] }

fn main() {}
