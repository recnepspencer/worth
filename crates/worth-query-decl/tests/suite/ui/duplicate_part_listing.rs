use worth_query_decl::worth_part;

pub struct Notice;

worth_part! { pub struct First;
    declare: [Notice],
}
worth_part! { pub struct Second;
    declare: [Notice],
}

fn main() {}
