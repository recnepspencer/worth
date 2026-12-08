use std::path::Path;

use cap_fs_ext::MetadataExt;
use cap_std::fs::Dir;
use sha2::{Digest, Sha256};

use super::{open_child_dir, open_child_file, Media};
use crate::InspectionDenial as Denial;

const MAX_DIRECTORY_DEPTH: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MediaSnapshot([u8; 32]);

impl MediaSnapshot {
    pub(crate) fn capture(media: &Media) -> Result<Self, Denial> {
        let mut fingerprints = InventoryFingerprint::default();
        observe_directory(&media.root, Path::new(""), 0, &mut fingerprints)?;
        let root = media
            .root
            .dir_metadata()
            .map_err(|error| Denial::io("store_root", error))?;
        let mut digest = Sha256::new();
        digest.update(b"worth-store-inspect/media-inventory/v1");
        digest.update(root.dev().to_le_bytes());
        digest.update(root.ino().to_le_bytes());
        digest.update(fingerprints.entries.to_le_bytes());
        for word in fingerprints.sum {
            digest.update(word.to_le_bytes());
        }
        Ok(Self(digest.finalize().into()))
    }

    pub(crate) const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

#[derive(Default)]
struct InventoryFingerprint {
    entries: u64,
    sum: [u64; 4],
}

impl InventoryFingerprint {
    fn add(&mut self, digest: [u8; 32]) {
        self.entries += 1;
        for (sum, bytes) in self.sum.iter_mut().zip(digest.chunks_exact(8)) {
            *sum = sum.wrapping_add(u64::from_le_bytes(
                bytes.try_into().expect("eight-byte word"),
            ));
        }
    }
}

fn observe_directory(
    dir: &Dir,
    prefix: &Path,
    depth: usize,
    fingerprints: &mut InventoryFingerprint,
) -> Result<(), Denial> {
    if depth >= MAX_DIRECTORY_DEPTH {
        return Err(super::untrusted("artifact_inventory"));
    }
    let entries = dir
        .entries()
        .map_err(|error| Denial::io("artifact_inventory", error))?;
    for entry in entries {
        let entry = entry.map_err(|error| Denial::io("artifact_inventory", error))?;
        let name = entry.file_name();
        let path = prefix.join(&name);
        let metadata = dir
            .symlink_metadata(&name)
            .map_err(|error| Denial::io("artifact_inventory", error))?;
        let mut digest = Sha256::new();
        let path_bytes = path.as_os_str().as_encoded_bytes();
        digest.update((path_bytes.len() as u64).to_le_bytes());
        digest.update(path_bytes);
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            digest.update(b"directory");
            let child = open_child_dir(dir, &name, "artifact_inventory")?;
            let opened = child
                .dir_metadata()
                .map_err(|error| Denial::io("artifact_inventory", error))?;
            digest.update(opened.dev().to_le_bytes());
            digest.update(opened.ino().to_le_bytes());
            observe_directory(&child, &path, depth + 1, fingerprints)?;
        } else {
            let file = open_child_file(dir, &name, "artifact_inventory")?;
            let metadata = &file.initial;
            digest.update(metadata.dev().to_le_bytes());
            digest.update(metadata.ino().to_le_bytes());
            digest.update(b"file");
            digest.update(metadata.len().to_le_bytes());
            let modified = metadata
                .modified()
                .map_err(|error| Denial::io("artifact_inventory", error))?;
            match modified.into_std().duration_since(std::time::UNIX_EPOCH) {
                Ok(duration) => {
                    digest.update([1]);
                    digest.update(duration.as_nanos().to_le_bytes());
                }
                Err(error) => {
                    digest.update([0]);
                    digest.update(error.duration().as_nanos().to_le_bytes());
                }
            }
        }
        fingerprints.add(digest.finalize().into());
    }
    Ok(())
}
