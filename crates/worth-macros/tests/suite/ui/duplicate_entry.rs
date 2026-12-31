worth_macros::worth_program! {
    struct Desk;
    name: "desk",
    entities: [
        Book,
        Book,
    ],
    authorization: policy(),
}
fn main() {}
