//! Bit rot in the page slots of a home on `FsMedia`: one flipped payload
//! byte fails the slot's checksum, and flipping it again heals it.

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// The size of one page slot.
pub const SLOT_BYTES: u64 = 4096;
/// Where a store keeps its page slots, under the home's directory.
pub const SLOTS: &str = "pages/slots.dat";
/// Bytes before a slot's payload.
const HEADER_BYTES: u64 = 16;

/// How many slots the store has written; the file ends inside the last.
pub fn slot_count(directory: &Path) -> u64 {
    fs::metadata(directory.join(SLOTS))
        .expect("the home has page slots")
        .len()
        .div_ceil(SLOT_BYTES)
}

/// Flips the first payload byte of `slot`, durably.
pub fn flip_slot(directory: &Path, slot: u64) {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(directory.join(SLOTS))
        .expect("the home has page slots");
    let at = slot * SLOT_BYTES + HEADER_BYTES;
    let mut byte = [0];
    file.seek(SeekFrom::Start(at)).unwrap();
    file.read_exact(&mut byte).unwrap();
    file.seek(SeekFrom::Start(at)).unwrap();
    file.write_all(&[byte[0] ^ 0x5a]).unwrap();
    file.sync_all().unwrap();
}

/// The first slot whose damage makes `damaged` answer true, found by
/// damaging each slot in turn and healing it again.
pub fn slot_where(directory: &Path, mut damaged: impl FnMut() -> bool) -> Option<u64> {
    (0..slot_count(directory)).find(|slot| {
        flip_slot(directory, *slot);
        let hit = damaged();
        flip_slot(directory, *slot);
        hit
    })
}

/// Copies a closed home's files from `from` into a fresh `to`.
pub fn copy_home(from: &Path, to: &Path) {
    let _ = fs::remove_dir_all(to);
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_home(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
