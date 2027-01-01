//! The calibrated two-factor mandate given to the external risk worker.
use crate::{
    verify_var_result, AdmissionError, Book, BookExposure, CovarianceMatrix, ExposureVector,
    FundProgram, MathError, RiskRefusal, VarInput, VarScenarioSlice, VarSpec, VarSummary,
};
use std::time::Duration;
use worth_jobs::{
    AdmissionMode, FamilyAnswer, FamilyLimits, JobAuthority, JobDispatcher, JobId, JobLimits,
    JobOptions, PartLayout, StagingPolicy, WorthJob,
};
use worth_query_decl::*;
use worth_query_host::{
    ChargedBytes, Confined,
    Demanded::{self, Refused},
    Draft, Error, GrantTarget, Session, SnapshotRead, StagedBlobId, Work,
};
use worth_query_open::{AnswerRejection, UploadedParts};
use worth_query_ops::{decode_admitted, DecodeBudget};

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
    #[worth(fk(name = "fund.scenario_book", on_delete = block))]
    pub book: EntityRef<Book>,
    pub calibration: Option<BlobField<Calibration>>,
    pub paths: u32,
    pub buckets: u32,
    pub horizon: u32,
    pub seed: u64,
}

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

#[worth_query_host::recipe(
    name = "fund.var",
    reads(Scenario::{BOOK, CALIBRATION, PATHS, BUCKETS, HORIZON, SEED}, Book::DESK)
)]
pub fn var_question(
    r: &Confined<'_, FundProgram, VarQuestion>,
    id: &EntityRef<Scenario>,
) -> Result<Mandate, Demanded<RiskRefusal>> {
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
}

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
#[worth_query_host::admit(for = VarRun)]
pub fn admit_var_run(
    q: &Mandate,
    summary: &VarSummary,
    parts: &UploadedParts<'_, VarRun>,
    work: &Work,
) -> Result<(), AnswerRejection<RiskRefusal>> {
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.var_mode")]
#[repr(u8)]
pub enum VarMode {
    Intraday = 0,
    Staged = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "fund.var_authority")]
#[repr(u8)]
pub enum VarAuthority {
    Workload {
        agent: EntityId,
    } = 0,
    DelegatedBranch {
        agent: EntityId,
        grant: EntityId,
        branch: u64,
    } = 1,
    DelegatedEntity {
        agent: EntityId,
        grant: EntityId,
        entity: EntityId,
    } = 2,
}

impl VarAuthority {
    fn from_job_authority(authority: JobAuthority) -> Result<Self, worth_jobs::Error> {
        match authority {
            JobAuthority::Workload(agent) => Ok(Self::Workload { agent }),
            JobAuthority::Delegated {
                agent,
                grant,
                target,
            } => match target {
                GrantTarget::Branch(b) => Ok(Self::DelegatedBranch {
                    agent,
                    grant,
                    branch: b.get(),
                }),
                GrantTarget::Entity(entity) => Ok(Self::DelegatedEntity {
                    agent,
                    grant,
                    entity,
                }),
                GrantTarget::Scope(_) => Err(worth_jobs::Error::InvalidConfig),
            },
        }
    }

    fn to_job_authority(&self) -> Result<JobAuthority, worth_jobs::Error> {
        match *self {
            Self::Workload { agent } => Ok(JobAuthority::Workload(agent)),
            Self::DelegatedBranch {
                agent,
                grant,
                branch,
            } => Ok(JobAuthority::Delegated {
                agent,
                grant,
                target: GrantTarget::Branch(worth_query_host::BranchId::new(branch)),
            }),
            Self::DelegatedEntity {
                agent,
                grant,
                entity,
            } => Ok(JobAuthority::Delegated {
                agent,
                grant,
                target: GrantTarget::Entity(entity),
            }),
        }
    }
}

#[worth_query_host::action(
    name = "fund.calibrate",
    subject = book,
    writes(Scenario)
)]
pub fn calibrate(
    d: &mut Draft<'_, FundProgram, Calibrate>,
    book: EntityRef<Book>,
    staged_blob: InlineBytes<64>,
    paths: u32,
    buckets: u32,
    horizon: u32,
    seed: u64,
) -> Result<EntityRef<Scenario>, Error> {
    let staged: StagedBlobId = decode_admitted(staged_blob.as_bytes(), DecodeBudget::STORED)
        .map_err(|_| Error::unsupported("staged", "invalid staged blob id"))?;
    let id = d.insert(Scenario {
        book,
        calibration: None,
        paths,
        buckets,
        horizon,
        seed,
    })?;
    d.attach_blob(id, Scenario::CALIBRATION, staged)?;
    Ok(id)
}

#[worth_query_host::action(
    as = RequestVar,
    name = "fund.request",
    subject = scenario,
    writes(VarRun),
    effect = external,
    with = JobDispatcher<FundProgram>
)]
pub fn request_var_action(
    d: &mut Draft<'_, FundProgram, RequestVar>,
    dispatcher: &JobDispatcher<FundProgram>,
    scenario: EntityRef<Scenario>,
    authority: VarAuthority,
    timeout_micros: u64,
    max_attempts: u32,
    mode: VarMode,
) -> Result<(EntityRef<VarRun>, JobId), worth_jobs::Error> {
    let options = JobOptions {
        authority: authority.to_job_authority()?,
        timeout: Duration::from_micros(timeout_micros),
        max_attempts,
    };
    let asked = d.request_answer::<VarRun>(scenario)?;
    let id = match mode {
        VarMode::Intraday => dispatcher.dispatch::<ComputeIntradayVarJob>(d, &asked, options)?,
        VarMode::Staged => dispatcher.dispatch::<ComputeVarJob>(d, &asked, options)?,
    };
    Ok((asked.row(), id))
}

pub fn request_var(
    s: &Session<FundProgram>,
    scenario: EntityRef<Scenario>,
    options: JobOptions,
    mode: VarMode,
) -> Result<(EntityRef<VarRun>, JobId), worth_jobs::Error> {
    let timeout_micros =
        u64::try_from(options.timeout.as_micros()).map_err(|_| worth_jobs::Error::InvalidConfig)?;
    let authority = VarAuthority::from_job_authority(options.authority)?;
    let plan = s
        .plan(RequestVar {
            scenario,
            authority,
            timeout_micros,
            max_attempts: options.max_attempts,
            mode,
        })
        .map_err(worth_query_host::Error::from)?;
    s.execute_checked(&plan, None, |_| Ok(()))
}
