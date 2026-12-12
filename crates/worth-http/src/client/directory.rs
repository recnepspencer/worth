use super::ClientBundle;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, ErrorKind, Write},
    path::{Component, Path},
    sync::atomic::{AtomicU64, Ordering},
};
use worth_query_host::{Derivation, Domain};

const MANIFEST: &str = ".worth-client-manifest.json";
type Files = BTreeMap<String, String>;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    contract_digest: String,
    files: Files,
}

struct Writer(std::path::PathBuf);
impl Drop for Writer {
    fn drop(&mut self) {
        drop(fs::remove_dir(&self.0));
    }
}

#[derive(Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct SyncReport {
    pub written: Vec<String>,
    pub unchanged: Vec<String>,
    pub removed: Vec<String>,
    pub contract_digest: [u8; 32],
}

struct Inspection {
    report: SyncReport,
    drift: Vec<String>,
    manifest: Option<Vec<u8>>,
}

fn invalid(path: &Path, reason: &str) -> io::Error {
    io::Error::new(
        ErrorKind::InvalidData,
        format!("{}: {reason}", path.display()),
    )
}

// The manifest is data, never a general-purpose list of filesystem paths.
fn generated(name: &str) -> bool {
    if matches!(
        name,
        "index.ts"
            | "__init__.py"
            | "runtime.ts"
            | "runtime.py"
            | "live.ts"
            | "live.py"
            | "media.ts"
            | "media.py"
            | "openapi.json"
    ) {
        return true;
    }
    let Some(("routes" | "types", file)) = name.split_once('/') else {
        return false;
    };
    let Some((stem, "ts" | "py")) = file.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && stem
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn check(path: &Path, dir: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
        Ok(meta) if (dir && meta.is_dir()) || (!dir && meta.is_file()) => Ok(true),
        Ok(_) => Err(invalid(path, "symlink or unexpected file type")),
    }
}

fn read(root: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
    let path = root.join(name);
    if name != MANIFEST && !generated(name) {
        return Err(invalid(&path, "invalid generated path"));
    }
    if let Some(parent) = path.parent() {
        check(parent, true)?;
    }
    if check(&path, false)? {
        fs::read(path).map(Some)
    } else {
        Ok(None)
    }
}

fn file_digest(data: &[u8]) -> String {
    let digest = Derivation::new(Domain::HttpRepresentation)
        .framed(b"client-file")
        .framed(data)
        .finish();
    super::digest_hex(&digest)
}

fn inspect_file(
    root: &Path,
    name: &str,
    previous: Option<&String>,
    writing: bool,
) -> io::Result<Option<Vec<u8>>> {
    let actual = read(root, name)?;
    if writing && let Some(current) = &actual {
        let Some(previous) = previous else {
            return Err(invalid(
                &root.join(name),
                "untracked file would be overwritten",
            ));
        };
        if file_digest(current) != *previous {
            return Err(invalid(&root.join(name), "modified generated file"));
        }
    }
    Ok(actual)
}

fn ownership(dir: &Path) -> io::Result<(Option<Vec<u8>>, Files)> {
    let root = dir.components().collect::<std::path::PathBuf>();
    let root = root.as_path();
    if root.as_os_str().is_empty() || root.components().any(|c| c == Component::ParentDir) {
        return Err(invalid(
            root,
            "expected a directory without parent traversal",
        ));
    }
    for ancestor in root.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        check(ancestor, true)?;
    }
    let prior = read(root, MANIFEST)?;
    let owned = match &prior {
        Some(bytes) => {
            serde_json::from_slice::<Manifest>(bytes)
                .map_err(|_| invalid(&root.join(MANIFEST), "invalid manifest"))?
                .files
        }
        None => Files::new(),
    };
    for (name, hash) in &owned {
        if !generated(name) || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid(&root.join(name), "invalid manifest entry"));
        }
    }
    Ok((prior, owned))
}

impl ClientBundle {
    fn inspect(&self, root: &Path, writing: bool) -> io::Result<Inspection> {
        let (prior, mut owned) = ownership(root)?;
        let mut report = SyncReport {
            written: vec![],
            unchanged: vec![],
            removed: vec![],
            contract_digest: self.digest,
        };
        let mut drift = Vec::new();
        let mut manifest = Files::new();
        for (name, content) in &self.files {
            let tracked = owned.remove(name);
            let bytes = content.as_bytes();
            let digest = file_digest(bytes);
            if tracked.as_ref() != Some(&digest) {
                drift.push(format!("manifest entry {name}"));
            }
            manifest.insert(name.clone(), digest);
            let actual = inspect_file(root, name, tracked.as_ref(), writing)?;
            if actual.as_deref() == Some(bytes) {
                report.unchanged.push(name.clone());
                continue;
            }
            let reason = if actual.is_some() {
                "changed"
            } else {
                "missing"
            };
            drift.push(format!("{reason} {name}"));
            report.written.push(name.clone());
        }
        for (name, previous) in owned {
            drift.push(format!("extra {name}"));
            if inspect_file(root, &name, Some(&previous), writing)?.is_some() {
                report.removed.push(name);
            }
        }
        let bytes = serde_json::to_vec_pretty(&Manifest {
            contract_digest: super::digest_hex(&self.digest),
            files: manifest,
        })?;
        let manifest = (prior.as_ref() != Some(&bytes)).then(|| {
            drift.push(format!(
                "{} {MANIFEST}",
                if prior.is_some() {
                    "changed"
                } else {
                    "missing"
                }
            ));
            bytes
        });
        Ok(Inspection {
            report,
            drift,
            manifest,
        })
    }

    /// Check actual bytes and manifest membership without modifying the directory.
    pub fn verify_dir(&self, dir: impl AsRef<Path>) -> io::Result<()> {
        let inspection = self.inspect(dir.as_ref(), false)?;
        if inspection.drift.is_empty() {
            Ok(())
        } else {
            Err(invalid(dir.as_ref(), &inspection.drift.join(", ")))
        }
    }

    /// Single writer. Preflight all destinations, replace each changed file
    /// atomically and publish the manifest last. Reports exclude the manifest.
    pub fn sync_dir(&self, dir: impl AsRef<Path>) -> io::Result<SyncReport> {
        self.sync(dir.as_ref())
    }

    fn sync(&self, root: &Path) -> io::Result<SyncReport> {
        let initial = self.inspect(root, true)?;
        if initial.drift.is_empty() {
            return Ok(initial.report);
        }
        // The devtools watcher takes this same directory lease. Check again
        // under the lease in case another writer finished after preflight.
        fs::create_dir_all(root)?;
        let lock = root.join(".worth-client-sync");
        fs::create_dir(&lock).map_err(|e| invalid(&lock, &e.to_string()))?;
        let _writer = Writer(lock);
        let Inspection {
            report, manifest, ..
        } = self.inspect(root, true)?;
        for name in &report.written {
            let body = self
                .files
                .get(name)
                .ok_or_else(|| invalid(root, "unknown output"))?;
            replace(&root.join(name), body.as_bytes())?;
        }
        for name in &report.removed {
            fs::remove_file(root.join(name))?;
        }
        if let Some(bytes) = manifest {
            replace(&root.join(MANIFEST), &bytes)?;
        }
        Ok(report)
    }
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid(path, "no parent directory"))?;
    fs::create_dir_all(parent)?;
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let (temp, mut file) = loop {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_extension(format!("worth-{}-{id}.tmp", std::process::id()));
        match File::create_new(&temp) {
            Ok(file) => break (temp, file),
            // A crashed writer may have used the same PID and counter.
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = file.write_all(bytes).and_then(|()| {
        drop(file);
        fs::rename(&temp, path)
    });
    if result.is_err() {
        drop(fs::remove_file(temp));
    }
    result
}
