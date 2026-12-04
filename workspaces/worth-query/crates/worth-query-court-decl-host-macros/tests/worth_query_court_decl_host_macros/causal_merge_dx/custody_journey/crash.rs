//! A child owns the Directory Home until the parent kills it at durable commit.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

const CHILD_HOME: &str = "WORTH_CUSTODY_CRASH_HOME";
const CHILD_WIDTH: &str = "WORTH_CUSTODY_CRASH_WIDTH";
const CHILD_PROBES: &str = "WORTH_CUSTODY_CRASH_PROBES";
const CHILD_CLOSE: &str = "WORTH_CUSTODY_CRASH_CLOSE";
const READY: &str = "coupled commit retained";

pub(super) fn kill_after_commit(
    path: &Path,
    width: u64,
    probes: usize,
    close: bool,
) -> (Vec<Vec<u8>>, Vec<Value>) {
    let test = concat!(module_path!(), "::commit_and_wait_for_process_kill");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test.split_once("::").unwrap().1, "--nocapture"])
        .env(CHILD_HOME, path)
        .env(CHILD_WIDTH, width.to_string())
        .env(CHILD_PROBES, probes.to_string())
        .env(CHILD_CLOSE, close.to_string())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let ready = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .any(|line| line.unwrap().ends_with(READY));
    if ready {
        child.kill().unwrap();
    }
    let status = child.wait().unwrap();
    assert!(ready && !status.success(), "coupled commit child: {status}");
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(9)
    );

    let payload = sidecar(path, ".payload");
    let trace = sidecar(path, ".trace");
    let retained = std::fs::read(&payload).unwrap();
    let states = serde_json::from_slice(&std::fs::read(&trace).unwrap()).unwrap();
    std::fs::remove_file(payload).unwrap();
    std::fs::remove_file(trace).unwrap();
    (vec![retained], states)
}

#[test]
fn commit_and_wait_for_process_kill() {
    let Some(home) = std::env::var_os(CHILD_HOME) else {
        return;
    };
    let home = Path::new(&home);
    let width = std::env::var(CHILD_WIDTH).unwrap().parse().unwrap();
    let probes = std::env::var(CHILD_PROBES).unwrap().parse().unwrap();
    let close = std::env::var(CHILD_CLOSE).unwrap().parse().unwrap();
    let (_workshop, retained, trace) = publish_before_reopen(home, width, probes, close);
    std::fs::write(sidecar(home, ".payload"), &retained[0]).unwrap();
    std::fs::write(sidecar(home, ".trace"), serde_json::to_vec(&trace).unwrap()).unwrap();
    let mut output = std::io::stdout().lock();
    writeln!(output, "{READY}").unwrap();
    output.flush().unwrap();
    drop(output);
    loop {
        std::thread::park();
    }
}

fn sidecar(home: &Path, suffix: &str) -> PathBuf {
    let mut name = home.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}
