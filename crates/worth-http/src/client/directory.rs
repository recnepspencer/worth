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

fn require_owned(path: &Path, previous: Option<&String>, current: &[u8]) -> io::Result<()> {
    let Some(previous) = previous else {
        return Err(invalid(path, "untracked file would be overwritten"));
    };
    if file_digest(current) != *previous {
        return Err(invalid(path, "modified generated file"));
    }
    Ok(())
}

fn validate_root(dir: &Path) -> io::Result<()> {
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
    Ok(())
}

fn valid_entry(name: &str, hash: &str) -> bool {
    generated(name) && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn ownership(root: &Path) -> io::Result<(Option<Vec<u8>>, Files)> {
    let prior = read(root, MANIFEST)?;
    let owned = match &prior {
        Some(bytes) => serde_json::from_slice::<Manifest>(bytes)
            .map_err(|_| {
                let reason = if serde_json::from_slice::<Files>(bytes)
                    .is_ok_and(|files| files.iter().all(|(name, hash)| valid_entry(name, hash)))
                {
                    "legacy client manifest. Move the existing output directory aside and regenerate into a fresh directory at the same path."
                } else {
                    "invalid manifest"
                };
                invalid(&root.join(MANIFEST), reason)
            })?
            .files,
        None => Files::new(),
    };
    for (name, hash) in &owned {
        if !valid_entry(name, hash) {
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
            let actual = read(root, name)?;
            if actual.as_deref() == Some(bytes) {
                report.unchanged.push(name.clone());
                continue;
            }
            let reason = if let Some(current) = actual {
                if writing {
                    require_owned(&root.join(name), tracked.as_ref(), &current)?;
                }
                "changed"
            } else {
                "missing"
            };
            drift.push(format!("{reason} {name}"));
            report.written.push(name.clone());
        }
        for (name, previous) in owned {
            drift.push(format!("extra {name}"));
            if let Some(current) = read(root, &name)? {
                if writing {
                    require_owned(&root.join(&name), Some(&previous), &current)?;
                }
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
        validate_root(dir.as_ref())?;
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
        validate_root(root)?;
        // Keep coordination metadata outside the managed tree. Even on
        // first sync a collision must leave every destination untouched.
        fs::create_dir_all(root)?;
        let canonical = root.canonicalize()?;
        let name = canonical
            .file_name()
            .ok_or_else(|| invalid(root, "expected output directory"))?;
        let dir = canonical.with_file_name(".worth-client-sync");
        check(&dir, true)?;
        fs::create_dir_all(&dir)?;
        let lock = dir.join(name);
        check(&lock, false)?;
        // The watcher uses the same OS lock. Keep its inode stable across
        // writers. Process exit releases the lease even on an interrupted sync.
        let writer = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock)?;
        writer.lock()?;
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
