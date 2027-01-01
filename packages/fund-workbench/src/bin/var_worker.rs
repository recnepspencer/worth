//! Feed the private pipe from serve_var. Both lanes ask the same VarRun.
#![forbid(unsafe_code)]
use fund_workbench::{compute_monte_carlo_var, AdmissionError, Calibration, ComputeVarJob};
use worth_query_ops::{decode_admitted, DecodeBudget};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    worth_jobs::serve::<ComputeVarJob>(|job| {
        let [input] = job.inputs() else {
            return Err("expected one calibration".into());
        };
        let bytes = job.download(*input, 0, 257)?;
        let model = decode_admitted::<Calibration>(&bytes, DecodeBudget::STORED)?;
        if job.question().model != model {
            return Err("calibration mismatch".into());
        }
        let answer = compute_monte_carlo_var(&job.question().input()?, |_| job.checkpoint())
            .map_err(|failure| -> Box<dyn std::error::Error> {
                match failure {
                    AdmissionError::Refused(error) => Box::new(error),
                    AdmissionError::Stopped(error) => error,
                }
            })?;
        job.progress(9500)?;
        for slice in answer.slices {
            job.part((slice.horizon_days, slice.quantile_bucket), slice)?;
        }
        Ok(answer.summary)
    })
}
