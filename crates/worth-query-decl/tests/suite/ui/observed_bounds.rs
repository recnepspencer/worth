use worth_query_decl::WorthObservedChannel;

#[derive(WorthObservedChannel)]
#[worth(observed = "cell.zero_entries", max_entries = 0, max_bytes = 64, stale_after_micros = 1)]
struct Entries(bool);

#[derive(WorthObservedChannel)]
#[worth(observed = "cell.zero_bytes", max_entries = 1, max_bytes = 0, stale_after_micros = 1)]
struct Bytes(bool);

#[derive(WorthObservedChannel)]
#[worth(observed = "cell.zero_interval", max_entries = 1, max_bytes = 64, stale_after_micros = 0)]
struct Interval(bool);

fn main() {}
