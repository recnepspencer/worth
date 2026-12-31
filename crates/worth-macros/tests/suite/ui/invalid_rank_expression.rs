use worth_macros::WorthEntity;

#[derive(WorthEntity)]
#[worth(name = "desk.item", rank(bad = 1))]
struct Item {
    x: i64,
}

fn main() {}
