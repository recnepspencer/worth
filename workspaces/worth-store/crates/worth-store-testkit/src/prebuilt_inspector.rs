//! Resolve the independently built inspector supplied by the Store test runner.

use std::path::PathBuf;

use serde::Deserialize;

const INSPECTOR_NAME: &str = "worth-store-inspect";

pub const STORE_INSPECTOR: StoreInspector = StoreInspector;

pub struct StoreInspector;

#[derive(Debug)]
pub enum PrebuiltInspectorRefusal {
    MissingManifest,
    ManifestRead(std::io::Error),
    InvalidManifest(serde_json::Error),
    UnsupportedManifest(u32),
    MissingExecutable,
    MissingFile(PathBuf),
}

#[derive(Deserialize)]
struct PrebuiltExecutables {
    schema: u32,
    executables: Vec<PrebuiltExecutable>,
}

#[derive(Deserialize)]
struct PrebuiltExecutable {
    package: String,
    binary: String,
    features: Vec<String>,
    path: PathBuf,
}

impl StoreInspector {
    pub fn path(&self) -> Result<PathBuf, PrebuiltInspectorRefusal> {
        let manifest = std::env::var_os("WORTH_PREBUILT_EXECUTABLES")
            .ok_or(PrebuiltInspectorRefusal::MissingManifest)?;
        let bytes = std::fs::read(manifest).map_err(PrebuiltInspectorRefusal::ManifestRead)?;
        let manifest: PrebuiltExecutables =
            serde_json::from_slice(&bytes).map_err(PrebuiltInspectorRefusal::InvalidManifest)?;
        if manifest.schema != 1 {
            return Err(PrebuiltInspectorRefusal::UnsupportedManifest(
                manifest.schema,
            ));
        }
        let executable = manifest
            .executables
            .into_iter()
            .find(|executable| {
                executable.package == INSPECTOR_NAME
                    && executable.binary == INSPECTOR_NAME
                    && executable.features.is_empty()
            })
            .ok_or(PrebuiltInspectorRefusal::MissingExecutable)?;
        if !executable.path.is_file() {
            return Err(PrebuiltInspectorRefusal::MissingFile(executable.path));
        }
        Ok(executable.path)
    }
}
