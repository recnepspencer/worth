use std::time::Duration;
use worth_query_host::{
    Dispatch, DriverOutcome, EffectDriver, EffectIntent, Home, Probe, ReconcileOutcome,
};

struct ImagePuller {
    start: fn(&Dispatch<'_>, &EffectIntent) -> Result<fn(Duration) -> Pull, DriverOutcome>,
    resolve_through: fn(&Probe<'_>) -> Option<ReconcileOutcome>,
}
enum Pull {
    Ready,
    Rejected,
    Lost,
    Running,
}
impl EffectDriver for ImagePuller {
    fn dispatch(&self, send: &Dispatch<'_>, intent: &EffectIntent) -> DriverOutcome {
        let poll = match (self.start)(send, intent) {
            Ok(job) => job,
            Err(outcome) => return outcome,
        };
        loop {
            match poll(Duration::from_secs(5)) {
                Pull::Ready => return DriverOutcome::Completed,
                Pull::Rejected => return DriverOutcome::Failed,
                Pull::Lost => return DriverOutcome::Uncertain,
                Pull::Running => {
                    if send.renew().is_err() {
                        return DriverOutcome::Uncertain;
                    }
                }
            }
        }
    }
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        (self.resolve_through)(probe).unwrap_or(ReconcileOutcome::StillUncertain)
    }
}
fn drive<P>(home: &Home<P>, driver: ImagePuller) -> Result<(), worth_query_host::Error> {
    home.effects().drive_effects(&driver, 8)?;
    Ok(())
}
fn main() {}
