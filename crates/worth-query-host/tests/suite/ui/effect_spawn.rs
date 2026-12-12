use worth_query_host::Dispatch;
fn leak(send: &Dispatch<'_>) { std::thread::spawn(move || send.key()); }
fn main() {}
