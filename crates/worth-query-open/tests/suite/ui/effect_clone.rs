use worth_query_ops::Dispatch;
fn copy<'a>(send: &Dispatch<'a>) -> Dispatch<'a> { (*send).clone() }
fn main() {}
