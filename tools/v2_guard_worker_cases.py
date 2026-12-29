"""Worker policy violations and controls planted in real production files."""

CONFIG = "crates/worth-home/src/config.rs"
ORDERED = "crates/worth-exec/src/ordered.rs"
SERIAL = "forced ExecutionRequestPolicy::Serial"
CAP = "literal worker cap"

WORKER_CASES = [
    ("serial Home default", CONFIG, "ExecutionRequestPolicy::host_default()",
     "ExecutionRequestPolicy::Serial", SERIAL),
    ("serial outside scratch_work", "crates/worth-exec/src/work.rs", "\nuse ",
     "\nfn bypass() { let _ = worth_exec::ExecutionRequestPolicy :: Serial; }\nuse ", SERIAL),
    ("grouped serial import", ORDERED, "\nuse ",
     "\nuse worth_exec::ExecutionRequestPolicy::{Automatic, Serial};\nuse ", SERIAL),
    ("fixed preset", "crates/worth-query-host/src/config/mod.rs", "\nuse ",
     "\nfn preset() { let _ = ExecutionRequestPolicy::Automatic(DESKTOP_WORKERS); }\nuse ",
     "Home defaults must inherit host parallelism"),
    ("worker cap after policy", ORDERED, ".min(items.len())", ".min(items.len())\n.min(16)", CAP),
    ("literal cap on worker binding", ORDERED, "\nuse ",
     "\nfn cap(n: usize) { let workers = n.min(8_usize); }\nuse ", CAP),
]

WORKER_CONTROLS = [
    ("policy in prose", CONFIG, "\nuse ", '\n// ExecutionRequestPolicy::Serial\nuse ', SERIAL),
    ("non-worker bound", ORDERED, "\nuse ", "\nfn bytes(width: usize) -> usize { width.min(8) }\nuse ", CAP),
    ("worker bound by workload", ORDERED, "\nuse ",
     "\nfn width(workers: usize, items: usize) -> usize { workers.min(items) }\nuse ", CAP),
]
