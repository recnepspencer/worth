//! What a court does to an archive in transit: carry it, and forge it the way
//! a source that lies would, sealing each forgery with its own digest.
use worth_foundational::Sha256Digest;
use worth_query_host::facade::branches::{ReviewArchive, ReviewArchiveDigest};

/// A closed Directory Home's files, kept to restore it as another Home holding
/// exactly this history. A Directory Home is bound to its directory, so it is
/// restored where it was.
pub(crate) struct SavedDirectory {
    path: std::path::PathBuf,
    saved: std::path::PathBuf,
}

impl SavedDirectory {
    pub(crate) fn save(path: &std::path::Path) -> Self {
        let saved = path.with_extension("origin");
        let _ = std::fs::remove_dir_all(&saved);
        copy_tree(path, &saved);
        Self {
            path: path.to_owned(),
            saved,
        }
    }

    /// Restore the saved files over the closed Home's, and answer its path.
    pub(crate) fn restore(&self) -> std::path::PathBuf {
        for entry in std::fs::read_dir(&self.path).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => std::fs::remove_dir_all(path).unwrap(),
                false => std::fs::remove_file(path).unwrap(),
            }
        }
        copy_tree(&self.saved, &self.path);
        self.path.clone()
    }
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy_tree(&entry.path(), &target),
            false => drop(std::fs::copy(entry.path(), target).unwrap()),
        }
    }
}

const HEADER: usize = 8 + 2;
const EPOCH: std::ops::Range<usize> = HEADER..HEADER + 32;
const PACKET_DIGEST: std::ops::Range<usize> = HEADER + 32..HEADER + 64;
const LENGTHS: usize = HEADER + 64;
const SECTIONS: usize = LENGTHS + 8;

fn sha(bytes: &[u8]) -> [u8; 32] {
    let mut digest = Sha256Digest::default();
    digest.update(bytes);
    digest.finish()
}

/// An archive as a lying source would send it: its sections edited, then
/// checksummed again, with the digest it now has.
pub(crate) struct Forged {
    pub(crate) bytes: Vec<u8>,
    pub(crate) digest: ReviewArchiveDigest,
}

fn lengths(bytes: &[u8]) -> (usize, usize) {
    let length = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    (length(LENGTHS), length(LENGTHS + 4))
}

/// The archive's packet and delta.
pub(crate) fn sections(archive: &ReviewArchive) -> (Vec<u8>, Vec<u8>) {
    let bytes = archive.bytes();
    let (packet, delta) = lengths(bytes);
    let packet_end = SECTIONS + packet;
    (
        bytes[SECTIONS..packet_end].to_vec(),
        bytes[packet_end..packet_end + delta].to_vec(),
    )
}

/// The archive with `epoch`, `packet` and `delta`, sealed again.
pub(crate) fn resealed(
    archive: &ReviewArchive,
    epoch: Option<[u8; 32]>,
    (packet, delta): (&[u8], &[u8]),
) -> Forged {
    let original = archive.bytes();
    let mut bytes = original[..LENGTHS].to_vec();
    if let Some(epoch) = epoch {
        bytes[EPOCH].copy_from_slice(&epoch);
    }
    bytes[PACKET_DIGEST].copy_from_slice(&sha(packet));
    bytes.extend_from_slice(&(packet.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&(delta.len() as u32).to_be_bytes());
    bytes.extend_from_slice(packet);
    bytes.extend_from_slice(delta);
    let checksum = sha(&bytes);
    bytes.extend_from_slice(&checksum);
    Forged {
        bytes,
        digest: ReviewArchiveDigest::from_bytes(checksum),
    }
}

/// The delta's content entries: where each begins, and its frame's length.
pub(crate) fn content_entries(delta: &[u8]) -> Vec<(usize, usize)> {
    let count = |at: usize| u32::from_be_bytes(delta[at..at + 4].try_into().unwrap()) as usize;
    let (frontiers, commits, content) = (count(8), count(12), count(16));
    let mut at = 20 + (1 + frontiers) * 72;
    for _ in 0..commits {
        at += 80;
        at += 1 + usize::from(delta[at]) * 40;
        let bodies = count(at);
        at += 4;
        for _ in 0..bodies {
            at += 4 + count(at);
        }
    }
    (0..content)
        .map(|_| {
            let entry = (at, count(at + 32));
            at += 36 + entry.1;
            entry
        })
        .collect()
}

/// The delta without its content entries.
pub(crate) fn without_content(delta: &[u8]) -> Vec<u8> {
    let first = content_entries(delta)
        .first()
        .map_or(delta.len(), |entry| entry.0);
    let mut stripped = delta[..first].to_vec();
    stripped[16..20].copy_from_slice(&0_u32.to_be_bytes());
    stripped
}
