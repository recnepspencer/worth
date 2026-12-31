use worth_macros::WorthEntity;

#[derive(WorthEntity)]
#[worth(name = "desk.item")]
struct Item {
    #[worth(rank(group = Membership))]
    order: i64,
}

fn main() {}
