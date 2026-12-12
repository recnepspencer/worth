use worth_query_host::Dispatch;

// Keep the diagnostic's bound in this fixture even without rust-src.
fn spawn(job: impl FnOnce() + Send + 'static) {
    std::thread::spawn(job);
}

fn leak(send: &Dispatch<'_>) {
    spawn(move || { let _ = send.key(); });
}

fn main() {}
