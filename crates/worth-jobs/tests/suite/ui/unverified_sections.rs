use worth_jobs::{PluginManifest, VerifiedPluginManifest};

fn inspect(manifest: PluginManifest) {
    let _ = manifest.sections();
    let _: VerifiedPluginManifest = manifest;
}

fn main() {}
