use worth_query_open::EffectRetry;
use worth_query_ops::{EffectRecord, EffectState};

fn change_policy(mut policy: EffectRetry) {
    policy.lease = 0;
    policy.max_runtime = 0;
}

fn rewrite_ledger(mut record: EffectRecord) {
    record.id = 0;
    record.intent.operation = 0;
    record.origin = record.origin();
    record.state = EffectState::Completed;
    record.claims = 0;
    record.progress.due = 0;
    record.dispatchable = true;
    let _ = record.bump();
    let _ = EffectRecord::reserve;
    let _ = EffectRecord::schedule;
    let _ = EffectRecord::decode;
    let _ = EffectRecord::cell;
}

fn main() {}
