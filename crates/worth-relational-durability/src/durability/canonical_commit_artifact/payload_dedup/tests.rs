use super::*;

/// Deterministic incompressible bytes, so only genuine repeats can shrink.
fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

fn operations(plan: &DedupPlan, logical: &[u8]) -> Vec<u8> {
    let mut stream = Vec::new();
    plan.emit_operations(logical, |bytes| {
        stream.extend_from_slice(bytes);
        Ok::<(), ()>(())
    })
    .unwrap();
    stream
}

fn expand(stream: &[u8], maximum: usize) -> Result<Vec<u8>, ()> {
    let mut out = Vec::new();
    walk_operations(
        stream,
        maximum,
        || (),
        |part| {
            match part {
                StoredOperation::Literal(bytes) => out.extend_from_slice(bytes),
                StoredOperation::Copy { len, distance } => {
                    let start = out.len() - distance;
                    out.extend_from_within(start..start + len);
                }
            }
            Ok(())
        },
    )?;
    Ok(out)
}

fn plan(logical: &[u8]) -> Option<DedupPlan> {
    DedupPlan::build(logical, |_| Ok::<(), ()>(())).unwrap()
}

/// One commit's lanes each carrying the same value between distinct framing.
fn lanes(values: &[&[u8]], copies: usize) -> Vec<u8> {
    let mut logical = noise(1, 300);
    for copy in 0..copies {
        for (index, value) in values.iter().enumerate() {
            logical.extend_from_slice(&noise(10 + (copy * values.len() + index) as u64, 40));
            logical.extend_from_slice(value);
        }
    }
    logical
}

#[test]
fn repeated_value_across_lanes_is_stored_once_and_expands_exactly() {
    let value = noise(7, 64 * 1024);
    let logical = lanes(&[&value], 4);
    let plan = plan(&logical).expect("four copies of one value shrink");
    assert!(
        plan.payload_len() < value.len() + 1024,
        "coded {} for a {} byte value",
        plan.payload_len(),
        value.len()
    );
    let stream = operations(&plan, &logical);
    assert_eq!(stream.len() + contracts_prefix_len(), plan.payload_len());
    assert_eq!(expand(&stream, logical.len()).unwrap(), logical);
    assert!(plan.matches_operations(&logical, &stream));
}

#[test]
fn replaced_value_stores_old_and_new_once_each() {
    let old = noise(21, 1024 * 1024);
    let new = noise(22, 1024 * 1024);
    let logical = lanes(&[&old, &new], 3);
    let plan = plan(&logical).expect("an update repeating both values shrinks");
    assert!(plan.payload_len() < old.len() + new.len() + 4096);
    assert_eq!(
        expand(&operations(&plan, &logical), logical.len()).unwrap(),
        logical
    );
}

#[test]
fn payload_without_large_repeats_keeps_its_logical_carriage() {
    assert!(plan(&noise(3, 256 * 1024)).is_none());
    assert!(plan(&noise(4, 2 * WINDOW - 1)).is_none());
    let mut short_repeats = noise(5, 4096);
    short_repeats.extend_from_slice(&short_repeats[..MIN_COPY / 2].to_vec());
    assert!(plan(&short_repeats).is_none());
}

#[test]
fn planning_is_deterministic_and_charges_every_scanned_byte() {
    let logical = lanes(&[&noise(9, 20_000)], 3);
    let mut charged = 0;
    let first = DedupPlan::build(&logical, |bytes| {
        charged += bytes;
        Ok::<(), ()>(())
    })
    .unwrap()
    .unwrap();
    assert_eq!(charged, logical.len() as u64);
    let second = plan(&logical).unwrap();
    assert_eq!(first.operations, second.operations);
    assert_eq!(operations(&first, &logical), operations(&second, &logical));
}

#[test]
fn stored_operations_outside_the_canonical_grammar_refuse() {
    let logical = lanes(&[&noise(11, 4096)], 2);
    let canonical = operations(&plan(&logical).unwrap(), &logical);
    let maximum = logical.len();
    // A copy reaching before the produced output.
    let mut early = vec![1, 0xaa];
    early.extend([0x80, 0x01, 0xc8, 0x01]);
    early.extend([0, 0]);
    assert!(expand(&early, maximum).is_err());
    // A copy shorter than the stored minimum.
    let mut short = vec![0x80, 0x02];
    short.extend(vec![7; 256]);
    short.extend([0x10, 0x80, 0x02, 0, 0]);
    assert!(expand(&short, maximum).is_err());
    // A copy overlapping its own output.
    let mut overlap = vec![0x80, 0x02];
    overlap.extend(vec![7; 256]);
    overlap.extend([0x80, 0x02, 0x80, 0x01, 0, 0]);
    assert!(expand(&overlap, maximum).is_err());
    // Trailing bytes after the final operation, and a truncated stream.
    let mut trailing = canonical.clone();
    trailing.push(0);
    assert!(expand(&trailing, maximum).is_err());
    assert!(expand(&canonical[..canonical.len() - 1], maximum).is_err());
    // A non-minimal length and an expansion beyond the logical ceiling.
    assert!(expand(&[0x81, 0x00, 0xaa, 0], maximum).is_err());
    assert!(expand(&canonical, maximum - 1).is_err());
}

#[test]
fn a_valid_but_noncanonical_coding_is_not_the_plan() {
    let logical = lanes(&[&noise(13, 8192)], 2);
    let plan = plan(&logical).unwrap();
    let mut literal_only = Vec::new();
    let mut varint = [0; 10];
    literal_only.extend_from_slice(leb128(logical.len(), &mut varint));
    literal_only.extend_from_slice(&logical);
    literal_only.push(0);
    assert_eq!(expand(&literal_only, logical.len()).unwrap(), logical);
    assert!(!plan.matches_operations(&logical, &literal_only));
}

#[test]
fn the_canonical_coding_of_a_fixed_payload_stays_byte_identical() {
    // Format contract: a version-13 coded payload is the single canonical plan
    // of its logical bytes, and readmission refuses any stored coding that a
    // re-plan does not reproduce. This known answer pins that plan.
    let logical = lanes(&[&noise(31, 5000), &noise(32, 300), &[0x5a; 1500]], 3);
    let stream = operations(&plan(&logical).unwrap(), &logical);
    let digest = <sha2::Sha256 as sha2::Digest>::digest(&stream);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(
        (stream.len(), hex.as_str()),
        (
            6471,
            "b30561699e3f1656908e4f3b071a24e635a92c2a6036b87af057701ebf33bab1"
        )
    );
}
