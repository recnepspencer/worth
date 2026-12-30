//! The sorted loss distribution cut into quantile buckets, and the one
//! binary frame each bucket travels in.
use super::digest::Fnv1a;
use super::error::MathError;
use super::number::{div_half_even, to_i64};

/// The most slices an answer may hold: the packed family's part limit.
pub const MAX_BUCKETS: u32 = 340;

/// The exact length of a slice frame.
pub const SLICE_BYTES: usize = 74;

const MAGIC: [u8; 4] = *b"FWVS";
const VERSION: u16 = 1;

/// One bucket of the simulated losses, sorted from the largest gain to the
/// largest loss and cut into nearly equal shares. `(horizon_days,
/// quantile_bucket)` is its key.
#[derive(Clone, Copy, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(namespace = "fund.varscenarioslice")]
pub struct VarScenarioSlice {
    pub horizon_days: u32,
    pub quantile_bucket: u32,
    pub path_count: u32,
    /// The digest of the question these losses answer.
    pub question: u64,
    pub min_loss_cents: i64,
    pub max_loss_cents: i64,
    /// To the nearest cent, ties to even.
    pub mean_loss_cents: i64,
    pub total_loss_cents: i128,
    /// FNV-1a over the frame before it.
    pub digest: u64,
}

impl VarScenarioSlice {
    /// The frame up to its digest.
    fn body(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(SLICE_BYTES);
        out.extend(MAGIC);
        out.extend(VERSION.to_le_bytes());
        out.extend(self.horizon_days.to_le_bytes());
        out.extend(self.quantile_bucket.to_le_bytes());
        out.extend(self.path_count.to_le_bytes());
        out.extend(self.question.to_le_bytes());
        out.extend(self.min_loss_cents.to_le_bytes());
        out.extend(self.max_loss_cents.to_le_bytes());
        out.extend(self.mean_loss_cents.to_le_bytes());
        out.extend(self.total_loss_cents.to_le_bytes());
        out
    }

    pub(super) fn check_digest(&self) -> Result<(), MathError> {
        if self.digest == frame_digest(&self.body()) {
            Ok(())
        } else {
            Err(MathError::SliceDigest {
                bucket: self.quantile_bucket,
            })
        }
    }
}

fn frame_digest(body: &[u8]) -> u64 {
    Fnv1a::new(&[]).bytes(body).finish()
}

/// The canonical frame: magic, version, then every field in declaration
/// order, little endian, `SLICE_BYTES` in all.
pub fn encode_slice(slice: &VarScenarioSlice) -> Vec<u8> {
    let mut out = slice.body();
    out.extend(slice.digest.to_le_bytes());
    out
}

/// Read one whole frame of at most `byte_limit` bytes. The limit is checked
/// before anything is read. A frame that decodes encodes to the same bytes;
/// whether its figures are true is for the answer's check to decide.
pub fn decode_slice(bytes: &[u8], byte_limit: usize) -> Result<VarScenarioSlice, MathError> {
    let found = bytes.len();
    if found > byte_limit {
        return Err(MathError::DecodeLimit {
            limit: byte_limit,
            found,
        });
    }
    let mut frame = Frame { rest: bytes, found };
    if frame.take()? != MAGIC {
        return Err(MathError::NotASlice);
    }
    let version = u16::from_le_bytes(frame.take()?);
    if version != VERSION {
        return Err(MathError::UnsupportedVersion { found: version });
    }
    let slice = VarScenarioSlice {
        horizon_days: u32::from_le_bytes(frame.take()?),
        quantile_bucket: u32::from_le_bytes(frame.take()?),
        path_count: u32::from_le_bytes(frame.take()?),
        question: u64::from_le_bytes(frame.take()?),
        min_loss_cents: i64::from_le_bytes(frame.take()?),
        max_loss_cents: i64::from_le_bytes(frame.take()?),
        mean_loss_cents: i64::from_le_bytes(frame.take()?),
        total_loss_cents: i128::from_le_bytes(frame.take()?),
        digest: u64::from_le_bytes(frame.take()?),
    };
    if !frame.rest.is_empty() {
        return Err(MathError::TrailingBytes {
            found: frame.rest.len(),
        });
    }
    slice.check_digest()?;
    Ok(slice)
}

struct Frame<'a> {
    rest: &'a [u8],
    found: usize,
}

impl Frame<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], MathError> {
        let (field, rest) = self
            .rest
            .split_first_chunk()
            .ok_or(MathError::Truncated { found: self.found })?;
        self.rest = rest;
        Ok(*field)
    }
}

/// How many of `paths` bucket `bucket` of `bucket_count` holds. The counts
/// differ by at most one and add up to `paths`.
pub(super) fn bucket_paths(paths: u32, bucket_count: u32, bucket: u32) -> u32 {
    // Within u32: at most MAX_PATHS * MAX_BUCKETS.
    let start = |bucket: u32| bucket * paths / bucket_count;
    start(bucket + 1) - start(bucket)
}

/// Cut `sorted`, the ascending losses of `paths` paths, into its slices.
pub(super) fn cut_slices(
    question: u64,
    horizon_days: u32,
    paths: u32,
    bucket_count: u32,
    mut sorted: impl Iterator<Item = i64>,
) -> Result<Vec<VarScenarioSlice>, MathError> {
    let cut = |quantile_bucket| {
        let path_count = bucket_paths(paths, bucket_count, quantile_bucket);
        let min_loss_cents = sorted.next().ok_or(MathError::BucketPaths {
            bucket: quantile_bucket,
        })?;
        let mut max_loss_cents = min_loss_cents;
        let mut total_loss_cents = i128::from(min_loss_cents);
        for (_, loss) in (1..path_count).zip(sorted.by_ref()) {
            max_loss_cents = loss;
            total_loss_cents += i128::from(loss);
        }
        let mean = div_half_even(total_loss_cents, i128::from(path_count))?;
        let slice = VarScenarioSlice {
            horizon_days,
            quantile_bucket,
            path_count,
            question,
            min_loss_cents,
            max_loss_cents,
            mean_loss_cents: to_i64(mean)?,
            total_loss_cents,
            digest: 0,
        };
        Ok(VarScenarioSlice {
            digest: frame_digest(&slice.body()),
            ..slice
        })
    };
    (0..bucket_count).map(cut).collect()
}
