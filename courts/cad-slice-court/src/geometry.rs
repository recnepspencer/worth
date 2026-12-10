//! The geometry producer: a pure function from a body's key and feature
//! lengths to its bounds, solid summary and mesh bytes, counting every
//! call so a gate can assert exactly how often it ran.
//!
//! `worth-query-host` lowers declared `required` producers but exposes no
//! door to register their code, so the host never runs them itself. The
//! slice therefore calls this producer in the very batch that edits the
//! features (see `assembly::settle_edit`), which keeps the outputs in the
//! edit's visible revision; the court reports the missing host door as a
//! platform gap rather than claiming platform settlement.

use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_decl::{Error, SpatialBox};

/// How far each body extends along y, whatever its features.
const DEPTH: i32 = 10;
/// The grid pitch bodies are placed on.
const PITCH: f64 = 50.0;
/// Bodies per grid row.
const ROW: u32 = 20;
/// Every mesh payload is padded to this many bytes: one blob chunk.
const MESH_BYTES: usize = 2048;

/// The authored features of one body: base extrusion length and boss
/// height.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Features {
    pub base: i32,
    pub boss: i32,
}

impl Features {
    /// The features body `key` is authored with.
    pub fn initial(key: u32) -> Self {
        let pick = |modulus: u32, floor: i32| floor + i32::try_from(key % modulus).unwrap_or(0);
        Self {
            base: pick(7, 10),
            boss: pick(5, 5),
        }
    }
}

/// What the producer settles for one body.
#[derive(Clone, Debug, PartialEq)]
pub struct Settled {
    pub bounds: SpatialBox<3>,
    pub volume: i64,
    pub mesh: Vec<u8>,
}

/// The geometry producer at one version, with its own call counter.
#[derive(Debug)]
pub struct GeometryProducer {
    version: u16,
    calls: AtomicU64,
}

impl GeometryProducer {
    pub fn new(version: u16) -> Self {
        Self {
            version,
            calls: AtomicU64::new(0),
        }
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    /// How many times [`GeometryProducer::settle`] ran.
    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::SeqCst)
    }

    /// Settles body `key` shaped by `features`.
    pub fn settle(&self, key: u32, features: Features) -> Result<Settled, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        expected(self.version, key, features)
    }
}

/// Where body `key` sits: its minimum corner.
fn origin(key: u32) -> [f64; 3] {
    [
        f64::from(key % ROW) * PITCH,
        f64::from(key / ROW) * PITCH,
        0.0,
    ]
}

/// The producer's output, computed without counting: the independent
/// oracle gates compare stored outputs against.
pub fn expected(version: u16, key: u32, features: Features) -> Result<Settled, Error> {
    let min = origin(key);
    let extent = [features.base, DEPTH, features.boss].map(f64::from);
    let max = [min[0] + extent[0], min[1] + extent[1], min[2] + extent[2]];
    let bounds = SpatialBox::new(min, max)?;
    let volume = i64::from(features.base) * i64::from(DEPTH) * i64::from(features.boss);
    Ok(Settled {
        bounds,
        volume,
        mesh: mesh_bytes(version, key, features),
    })
}

/// A deterministic mesh payload: a header naming the producer version,
/// key and features, then a pseudo-random vertex stream seeded by them.
fn mesh_bytes(version: u16, key: u32, features: Features) -> Vec<u8> {
    let mut mesh = Vec::with_capacity(MESH_BYTES);
    mesh.extend_from_slice(b"slice.mesh\0");
    mesh.extend_from_slice(&version.to_le_bytes());
    mesh.extend_from_slice(&key.to_le_bytes());
    mesh.extend_from_slice(&features.base.to_le_bytes());
    mesh.extend_from_slice(&features.boss.to_le_bytes());
    let mut state = u64::from(key) << 32 | u64::from(version) << 16 | 0x9E37;
    state ^= u64::from(features.base.unsigned_abs()) << 8 ^ u64::from(features.boss.unsigned_abs());
    while mesh.len() < MESH_BYTES {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        mesh.extend_from_slice(&state.to_le_bytes());
    }
    mesh.truncate(MESH_BYTES);
    mesh
}
