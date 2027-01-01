use super::*;
use worth_query_decl::lowering::encode_column;
use worth_query_host::KeyVersion;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

fn during_last_sync(build: impl Fn(&World) -> Test<Vec<u8>>) -> Test {
    // Count file syncs through the final action on an identical healthy home.
    let syncs = {
        let w = world()?;
        exchange(&w, &build(&w)?, 204)?;
        let ops = worth_query_ops::OpsHome::new(&w.home).media_counters();
        ops.full_syncs + ops.barrier_syncs
    };
    let disk = RamDisk::new();
    let fault = FaultPlan::crash_at(MediaOp::Sync, syncs, FaultEffect::CrashAfter);
    let w = open_on(RamMedia::with_faults(&disk, fault), 1, true)?;
    let reply = exchange(&w, &build(&w)?, 404)?;
    assert_eq!(disk.crashes(), 1);
    let problem: serde_json::Value = serde_json::from_slice(split(&reply)?.1)?;
    assert_eq!(
        problem.get("code"),
        Some(&serde_json::json!("NOT_AVAILABLE"))
    );
    assert_eq!(problem.get("status"), Some(&serde_json::json!(404)));
    assert!(problem.get("say").is_none());
    Ok(())
}

#[test]
fn a_lost_attachment_acknowledgement_is_withheld() -> Test {
    during_last_sync(|_| {
        Ok(request(
            "POST",
            "/file",
            "owner",
            FORM,
            &[PART, b"file", END].concat(),
        ))
    })
}

#[test]
fn lost_seal_and_rotation_acknowledgements_are_withheld() -> Test {
    let seal = request(
        "POST",
        "/pin",
        "owner",
        "Secret-Operation: seal\r\n",
        encode_column(&Pin::new("value")?)?.as_bytes(),
    );
    during_last_sync(|_| Ok(seal.clone()))?;
    during_last_sync(|w| {
        exchange(w, &seal, 204)?;
        w.keys.activate_version(KeyVersion::new(2), [8; 32])?;
        Ok(request(
            "POST",
            "/pin",
            "owner",
            "Secret-Operation: rotate\r\n",
            b"",
        ))
    })
}
