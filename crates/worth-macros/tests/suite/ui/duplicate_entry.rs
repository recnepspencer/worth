worth_macros::worth_program! {
    struct Desk;
    name: "desk",

    
    declare: [Book,
        Book],
    authorization: policy(),
}
fn main() {}
