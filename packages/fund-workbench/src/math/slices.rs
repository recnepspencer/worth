//! Quantile buckets of the sorted loss distribution. WORTH encodes each
//! bucket as a typed family payload. The checksum covers the logical fields
//! independently of the transport encoding.
use super::digest::Fnv1a;
use super::error::MathError;
use super::number::{div_half_even, to_i64};

/// The most slices an answer may hold: the packed family's part limit.
pub const MAX_BUCKETS: u32 = 340;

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
    /// FNV-1a over the domain, version and preceding fields.
    pub digest: u64,
}

impl VarScenarioSlice {
    /// The checksum of the supplied numbers, independent of `digest`.
    /// Keep the original domain, version and little-endian field order.
    /// Admission also checks the figures, since anyone can recompute this.
    pub fn computed_digest(&self) -> u64 {
        Fnv1a::new(b"FWVS")
            .bytes(&1_u16.to_le_bytes())
            .bytes(&self.horizon_days.to_le_bytes())
            .bytes(&self.quantile_bucket.to_le_bytes())
            .bytes(&self.path_count.to_le_bytes())
            .bytes(&self.question.to_le_bytes())
            .bytes(&self.min_loss_cents.to_le_bytes())
            .bytes(&self.max_loss_cents.to_le_bytes())
            .bytes(&self.mean_loss_cents.to_le_bytes())
            .bytes(&self.total_loss_cents.to_le_bytes())
            .finish()
    }

    pub(super) fn check_digest(&self) -> Result<(), MathError> {
        if self.digest == self.computed_digest() {
            Ok(())
        } else {
            Err(MathError::SliceDigest {
                bucket: self.quantile_bucket,
            })
        }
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
            digest: slice.computed_digest(),
            ..slice
        })
    };
    (0..bucket_count).map(cut).collect()
}
