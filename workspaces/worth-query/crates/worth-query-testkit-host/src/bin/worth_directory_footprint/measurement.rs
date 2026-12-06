use super::allocation;
use std::{collections::BTreeMap, path::Path};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;

#[derive(Default)]
pub(super) struct DirectorySize(BTreeMap<String, u64>);

impl DirectorySize {
    pub(super) fn read(path: &Path) -> Self {
        let mut bytes = BTreeMap::new();
        for entry in path.read_dir().unwrap() {
            let entry = entry.unwrap();
            let first = entry.file_name().into_string().unwrap();
            if entry.file_type().unwrap().is_dir() {
                for child in entry.path().read_dir().unwrap() {
                    let child = child.unwrap();
                    let boundary = child.file_name().into_string().unwrap();
                    bytes.insert(format!("{first}/{boundary}"), subtree_bytes(&child.path()));
                }
            } else {
                bytes.insert(first, entry.metadata().unwrap().len());
            }
        }
        Self(bytes)
    }

    pub(super) fn bytes(&self) -> u64 {
        self.0.values().sum()
    }

    pub(super) fn growth_since<'a>(&'a self, before: &'a Self) -> BTreeMap<&'a str, i64> {
        self.0
            .keys()
            .chain(before.0.keys())
            .filter_map(|path| {
                let change = self.0.get(path).copied().unwrap_or_default() as i64
                    - before.0.get(path).copied().unwrap_or_default() as i64;
                (change != 0).then_some((path.as_str(), change))
            })
            .collect()
    }
}

pub(super) fn stage<T>(
    label: &str,
    path: &Path,
    clock: &WorthQueryAdmissionClock,
    operation: impl FnOnce() -> T,
) -> T {
    allocation::start_stage();
    let started = clock.now();
    let output = operation();
    let (live, peak) = allocation::sample();
    let elapsed = clock.now().duration_since(started);
    let (rss, peak_rss) = working_set();
    let disk = DirectorySize::read(path);
    println!(
        "{label}: live={live} peak={peak} rss={rss} process_peak_rss={peak_rss} disk={} ms={}",
        disk.bytes(),
        elapsed.as_millis()
    );
    output
}

fn subtree_bytes(path: &Path) -> u64 {
    let metadata = path.metadata().unwrap();
    if metadata.is_dir() {
        path.read_dir()
            .unwrap()
            .map(|entry| subtree_bytes(&entry.unwrap().path()))
            .sum()
    } else {
        metadata.len()
    }
}

#[cfg(windows)]
fn working_set() -> (u64, u64) {
    // The sampler runs out of process, so loading it does not inflate the court's RSS.
    let command = format!(
        "$p = Get-Process -Id {}; Write-Output $p.WorkingSet64; Write-Output $p.PeakWorkingSet64",
        std::process::id(),
    );
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &command])
        .output()
        .expect("sample Windows process working set");
    assert!(output.status.success(), "Windows process sample failed");
    let text = String::from_utf8(output.stdout).unwrap();
    let mut bytes = text.lines().map(|line| line.trim().parse().unwrap());
    (bytes.next().unwrap(), bytes.next().unwrap())
}

#[cfg(not(windows))]
fn working_set() -> (u64, u64) {
    (0, 0)
}
