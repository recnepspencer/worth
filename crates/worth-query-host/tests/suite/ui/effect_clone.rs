use worth_query_host::Dispatch;
fn copy<'a>(send: &Dispatch<'a>) -> Dispatch<'a> { (*send).clone() }
fn main() {}
