//! The calibrated two-factor mandate given to the external risk worker.
use crate::{
    verify_var_result, AdmissionError, Book, BookExposure, CovarianceMatrix, ExposureVector,
    FundProgram, MathError, RiskRefusal, VarInput, VarScenarioSlice, VarSpec, VarSummary,
};
use worth_jobs::{
    AdmissionMode, FamilyLimits, JobId, JobLimits, JobOptions, StagingPolicy, WorthJob,
};
use worth_query_decl::*;
use worth_query_host::{ChargedBytes, Demanded::Refused, Error, Run, Session, SnapshotRead};
use worth_query_open::{AnswerRejection, HomeBuilder};

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.calibration")]
pub struct Calibration {
    pub equity_bps: u32,
    pub fx_bps: u32,
    pub correlation_bps: i32,
    pub fx_delta_cents: i64,
}

#[derive(WorthEntity)]
#[worth(name = "fund.scenario")]
pub struct Scenario {
    #[worth(link = ScenarioBook)]
    pub book: EntityRef<Book>,
    pub calibration: Option<BlobField<Calibration>>,
    pub paths: u32,
    pub buckets: u32,
    pub horizon: u32,
    pub seed: u64,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(
    name = "fund.scenario_book",
    from = Scenario,
    to = Book,
    max_out = 1,
    on_delete = block
)]
pub struct ScenarioBook;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "fund.mandate")]
pub struct Mandate {
    pub exposure: i64,
    pub model: Calibration,
    pub source: BlobField<Calibration>,
    pub paths: u32,
    pub buckets: u32,
    pub horizon: u32,
    pub seed: u64,
}
impl Mandate {
    pub fn input(&self) -> Result<VarInput, MathError> {
        let model = &self.model;
        let rho = f64::from(model.correlation_bps) / 10_000.;
        let covariance = CovarianceMatrix::from_correlation(
            &[
                f64::from(model.equity_bps) / 10_000.,
                f64::from(model.fx_bps) / 10_000.,
            ],
            &[vec![1., rho], vec![rho, 1.]],
        )?;
        VarInput::new(VarSpec {
            covariance,
            exposures: vec![ExposureVector {
                delta_cents: vec![self.exposure, model.fx_delta_cents],
                gamma_cents: vec![0, 0],
            }],
            paths: self.paths,
            bucket_count: self.buckets,
            horizon_days: self.horizon,
            seed: self.seed,
        })
    }
}
#[derive(worth_query_decl::WorthRecipe)]
#[worth(
    name = "fund.var",
    question = EntityRef<Scenario>,
    output = Mandate,
    refusal = RiskRefusal,
    reads(Scenario::{BOOK, CALIBRATION, PATHS, BUCKETS, HORIZON, SEED}, Book::DESK),
    memo(Scenario::BOOK, Scenario::CALIBRATION, Scenario::PATHS, Scenario::BUCKETS, Scenario::HORIZON, Scenario::SEED, Book::DESK)
)]
pub struct VarQuestion;
#[derive(WorthEntity)]
#[worth(name = "fund.var_run", answers = VarQuestion)]
pub struct VarRun {
    pub scenario: EntityRef<Scenario>,
    #[worth(evidence)]
    pub asked: EvidenceRef<VarQuestion>,
    #[worth(answer = job)]
    pub summary: Option<VarSummary>,
}
#[derive(WorthEntity)]
#[worth(name = "fund.var_slice", part_of = VarRun, key(horizon, bucket))]
pub struct VarScenarioSliceRow {
    pub owner: EntityRef<VarRun>,
    pub horizon: u32,
    pub bucket: u32,
    #[worth(payload)]
    pub data: Option<BlobField<VarScenarioSlice>>,
}
impl FamilyAnswer for VarRun {
    type Part = VarScenarioSliceRow;
    fn layout(q: &Mandate) -> Result<Vec<PartLayout<Self::Part>>, worth_query_decl::Error> {
        Ok((0..q.buckets)
            .map(|bucket| ((q.horizon, bucket), ()))
            .collect())
    }
}

pub const STAGING: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/var",
    max_open_branches: 8,
    require_quorum: true,
};
pub const MAX_BLOB_CHUNK_BYTES: usize = 64 * 1024;
const LIMITS: JobLimits = JobLimits {
    max_upload_bytes: MAX_BLOB_CHUNK_BYTES,
    max_staged_blobs: 2,
    max_staged_bytes: 128 * 1024,
    max_completion_bytes: 16 * 1024,
    family: Some(FamilyLimits {
        max_parts: FamilyLimits::MAX_PARTS,
        max_part_bytes: 128,
        max_bytes: 64 * 1024,
    }),
    ..JobLimits::DEFAULT
};
pub struct ComputeVarJob;
pub struct ComputeIntradayVarJob;
impl WorthJob for ComputeVarJob {
    const DESTINATION: u64 = 81;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = PurposeId::new(7);
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(STAGING);
    const LIMITS: JobLimits = LIMITS;
    type Answer = VarRun;
}
impl WorthJob for ComputeIntradayVarJob {
    const DESTINATION: u64 = 81;
    const OPERATION: u64 = 2;
    const PURPOSE: PurposeId = PurposeId::new(7);
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const LIMITS: JobLimits = LIMITS;
    type Answer = VarRun;
}

#[derive(WorthAction)]
#[worth(name = "fund.calibrate", writes(Scenario, ScenarioBook))]
pub struct Calibrate {}
#[derive(WorthAction)]
#[worth(name = "fund.request", writes(VarRun, worth_jobs::JobRun), effect = external)]
pub struct RequestVar {}

pub fn request_var(
    jobs: &worth_jobs::JobHost<FundProgram>,
    s: &Session<FundProgram>,
    scenario: EntityRef<Scenario>,
    options: JobOptions,
    mode: VarMode,
) -> Result<(EntityRef<VarRun>, JobId), worth_jobs::Error> {
    Ok(
        s.try_act::<_, _, worth_jobs::Error>(Run::fresh(scenario, RequestVar {}), |d, _| {
            let asked = d.request_answer::<VarRun>(scenario)?;
            let id = match mode {
                VarMode::Intraday => jobs.dispatch::<ComputeIntradayVarJob>(d, &asked, options)?,
                VarMode::Staged => jobs.dispatch::<ComputeVarJob>(d, &asked, options)?,
            };
            Ok((asked.row(), id))
        })?
        .executed()?
        .0,
    )
}
#[derive(Clone, Copy)]
pub enum VarMode {
    Intraday,
    Staged,
}

pub(crate) fn install(builder: HomeBuilder<FundProgram>) -> HomeBuilder<FundProgram> {
    builder
        .bind_recipe::<VarQuestion>(|r, id| {
            let missing = Refused(RiskRefusal::Missing);
            let book = r
                .field(*id, Scenario::BOOK)?
                .present()
                .ok_or_else(|| missing.clone())?;
            let exposure = r
                .output::<BookExposure>(book)?
                .ok_or_else(|| missing.clone())?;
            let source = r
                .field(*id, Scenario::CALIBRATION)?
                .present()
                .flatten()
                .ok_or_else(|| missing.clone())?;
            let model = r
                .decode_blob(*id, Scenario::CALIBRATION, 256, |reader| {
                    let mut bytes = Vec::new();
                    reader
                        .read_to_end(&mut bytes)
                        .map_err(|_| Error::not_found_entity(id.id()))?;
                    Ok(decode_admitted(&bytes, DecodeBudget::STORED)?)
                })?
                .ok_or_else(|| missing.clone())?;
            let q = Mandate {
                model,
                source,
                exposure: exposure.net_cents,
                paths: r
                    .field(*id, Scenario::PATHS)?
                    .present()
                    .ok_or_else(|| missing.clone())?,
                buckets: r
                    .field(*id, Scenario::BUCKETS)?
                    .present()
                    .ok_or_else(|| missing.clone())?,
                horizon: r
                    .field(*id, Scenario::HORIZON)?
                    .present()
                    .ok_or_else(|| missing.clone())?,
                seed: r.field(*id, Scenario::SEED)?.present().ok_or(missing)?,
            };
            q.input().map_err(|_| Refused(RiskRefusal::Invalid))?;
            Ok(q)
        })
        .bind_answer_check::<VarRun>(|q, summary, parts, work| {
            let invalid = || AnswerRejection::refused(RiskRefusal::Invalid);
            let input = q.input().map_err(|_| invalid())?;
            let mut slices = Vec::new();
            for (key, _) in parts.entries() {
                slices.push(parts.open(key, work)?.ok_or_else(invalid)?);
            }
            match verify_var_result(&input, summary, &slices, &mut |units| {
                work.charge(units, ChargedBytes::ZERO)
            }) {
                Ok(()) => Ok(()),
                Err(AdmissionError::Refused(_)) => Err(invalid()),
                Err(AdmissionError::Stopped(stop)) => Err(stop.into()),
            }
        })
}
