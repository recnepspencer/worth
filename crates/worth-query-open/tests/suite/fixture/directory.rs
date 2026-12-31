//! Reopen a closed Directory in a fresh instance of the same suite test.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

pub fn read<const N: usize>(input: &mut dyn Read) -> [u8; N] {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes).unwrap();
    bytes
}

pub fn reopen(test: &str, prepare: fn(&Path) -> Vec<u8>, check: fn(&Path, &mut dyn Read)) {
    const CHILD: &str = "WORTH_REOPEN_DIRECTORY";
    if let Some(path) = std::env::var_os(CHILD) {
        check(Path::new(&path), &mut std::io::stdin().lock());
        // A filter matching zero tests must not count as a successful reopen.
        std::process::exit(42);
    }
    let scratch = std::env::temp_dir().join(format!(
        "worth-{}-{}",
        test.replace("::", "-"),
        std::process::id()
    ));
    std::fs::create_dir(&scratch).unwrap();
    let path = scratch.join("home");
    let selection = prepare(&path);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .env(CHILD, &path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&selection).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(42));
    std::fs::remove_dir_all(scratch).unwrap();
}
