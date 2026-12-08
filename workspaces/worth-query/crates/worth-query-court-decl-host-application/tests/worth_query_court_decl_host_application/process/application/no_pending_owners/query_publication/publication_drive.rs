use super::*;

pub(super) fn drive(
    medium: &dyn QueryObligationsMedium,
    frame: &QueryObligationFrame,
    execution: &ExecutionRequest<'_, '_>,
) -> Outcome {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match medium.advance_publication(execution, frame) {
            Outcome::Pending | Outcome::Staged => {
                assert!(
                    Instant::now() < deadline,
                    "the original Query publication must settle"
                );
                std::thread::yield_now();
            }
            terminal @ (Outcome::Committed(_)
            | Outcome::ProvenNoEffect(_)
            | Outcome::Refused(_)
            | Outcome::Unresolved) => return terminal,
        }
    }
}
