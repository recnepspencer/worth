//! Funding Gate 1, one binary: the 200-body vertical slice on RAM and
//! directory homes, three degraded reopens, warm point reads behind 100
//! checkpoints, and mutants proving the gates go red.

mod suite {
    mod degraded_reopen;
    mod gates;
    mod lifecycle;
    mod mutant_proofs;
    mod vertical_slice;
    mod warm_point_reads;
}

use std::path::PathBuf;

use cad_slice_court::{
    open_dir, open_ram, populate, Cast, Features, GeometryProducer, Placed, Slice,
};
use worth_query_decl::WorthProgram;
use worth_query_host::{Home, RamDisk};

/// Bodies in the slice.
pub const BODIES: u32 = 200;

/// Where a home lives: a RAM disk or a directory on the real file system.
pub enum Medium {
    Ram(RamDisk),
    Dir(PathBuf),
}

impl Medium {
    pub fn ram() -> Self {
        Self::Ram(RamDisk::new())
    }

    /// A fresh directory under the target's scratch space.
    pub fn dir(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("cad-slice-court")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Self::Dir(dir)
    }

    /// Opens program `P`'s home here: fresh the first time, recovered
    /// from what the last home left on every later call.
    pub fn open<P: WorthProgram>(&self) -> Home<P> {
        match self {
            Self::Ram(disk) => open_ram(disk),
            Self::Dir(dir) => open_dir(dir),
        }
        .expect("the slice home opens")
    }

    /// Flips one bit of the stored blob chunk holding exactly `bytes`, as
    /// bit rot would, while no home is open on this directory.
    pub fn flip_stored_byte(&self, bytes: &[u8]) {
        let Self::Dir(dir) = self else {
            panic!("only a directory medium is flipped on disk")
        };
        let mut pending = vec![dir.join("blobs").join("chunks")];
        while let Some(next) = pending.pop() {
            for entry in std::fs::read_dir(&next).expect("a chunk directory") {
                let path = entry.expect("a chunk entry").path();
                if path.is_dir() {
                    pending.push(path);
                } else if std::fs::read(&path).expect("a chunk") == bytes {
                    let mut flipped = bytes.to_vec();
                    flipped[100] ^= 0x01;
                    std::fs::write(&path, flipped).expect("the chunk is rewritten");
                    return;
                }
            }
        }
        panic!("no stored chunk holds those bytes")
    }

    /// Closes `home` cleanly and opens a brand-new home on what it left.
    pub fn reboot<P: WorthProgram, Q: WorthProgram>(&self, home: Home<P>) -> Home<Q> {
        home.close().expect("the slice home closes cleanly");
        drop(home);
        self.open()
    }
}

/// The slice as the court authored it: who acts, what was placed and the
/// features each body has now.
pub struct World {
    pub cast: Cast,
    pub placed: Vec<Placed>,
    pub features: Vec<Features>,
}

/// Opens a fresh home on `medium` and places [`BODIES`] bodies, each with
/// its derived outputs, then checkpoints. The producer runs once per body.
pub fn build(medium: &Medium) -> (Home<Slice>, World) {
    let home = medium.open::<Slice>();
    let cast = Cast::register(&home).expect("the cast registers");
    let producer = GeometryProducer::new(1);
    let placed = {
        let designer = home.session(cast.designer).expect("a designer session");
        populate(&designer, &producer, 0..BODIES).expect("the bodies are placed")
    };
    assert_eq!(
        producer.calls(),
        u64::from(BODIES),
        "one settlement per body"
    );
    home.checkpoint().expect("the populated home checkpoints");
    let features = (0..BODIES).map(Features::initial).collect();
    (
        home,
        World {
            cast,
            placed,
            features,
        },
    )
}

/// The index of body `key` in a world's placement order.
pub fn index(key: u32) -> usize {
    usize::try_from(key).expect("a body key indexes the placement")
}
