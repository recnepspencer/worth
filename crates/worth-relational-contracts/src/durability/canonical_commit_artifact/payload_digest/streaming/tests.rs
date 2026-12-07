use super::*;

fn slice_digest(payload: &[u8]) -> Result<Digest, Refusal> {
    Digest::canonical_payload_digest_for_test(7, 11, payload)
}

fn streamed(payload: &[u8], chunk: usize) -> Result<Digest, Refusal> {
    let mut digest = StreamingPayloadDigest::new(7, 11, payload.len() as u64);
    for part in payload.chunks(chunk.max(1)) {
        digest.update(part)?;
    }
    digest.finish()
}

fn text(wire: &mut Vec<u8>, value: &str) {
    match value.len() {
        length @ 0..=31 => wire.push(0xa0 | length as u8),
        length @ 32..=255 => wire.extend([0xd9, length as u8]),
        length @ 256..=65535 => {
            wire.push(0xda);
            wire.extend((length as u16).to_be_bytes());
        }
        length => {
            wire.push(0xdb);
            wire.extend((length as u32).to_be_bytes());
        }
    }
    wire.extend(value.as_bytes());
}

/// One value of every MessagePack marker family, nested under each container width.
fn every_marker_family() -> Vec<u8> {
    let mut wire = vec![0xdf, 0, 0, 0, 3];
    text(&mut wire, "scalars");
    wire.push(0xdd);
    wire.extend(30_u32.to_be_bytes());
    wire.extend([0x05, 0xe3, 0xc0, 0xc2, 0xc3, 0xcc, 0xff, 0xcd, 1, 2]);
    wire.extend([0xce, 1, 2, 3, 4, 0xcf, 1, 2, 3, 4, 5, 6, 7, 8]);
    wire.extend([
        0xd0, 0x80, 0xd1, 1, 2, 0xd2, 1, 2, 3, 4, 0xd3, 1, 2, 3, 4, 5, 6, 7, 8,
    ]);
    wire.extend([0xca, 1, 2, 3, 4, 0xcb, 1, 2, 3, 4, 5, 6, 7, 8]);
    wire.extend([0xd4, 9, 1, 0xd5, 9, 1, 2, 0xd6, 9, 1, 2, 3, 4]);
    wire.extend([0xd7, 9, 1, 2, 3, 4, 5, 6, 7, 8]);
    wire.extend([0xd8, 9]);
    wire.extend([0x5a; 16]);
    wire.extend([0xc7, 2, 9, 1, 2, 0xc8, 0, 1, 9, 1, 0xc9, 0, 0, 0, 1, 9, 1]);
    wire.extend([0xc4, 2, 1, 2, 0xc5, 0, 1, 7, 0xc6, 0, 0, 0, 1, 7]);
    text(&mut wire, "a short text");
    text(&mut wire, &"m".repeat(200));
    text(&mut wire, &"w".repeat(4000));
    text(&mut wire, &"l".repeat(70_000));
    text(&mut wire, "nested");
    wire.extend([
        0x92, 0xdc, 0, 2, 0x81, 0xa1, b'k', 0x90, 0x80, 0xde, 0, 1, 0xa1, b'v',
    ]);
    wire.extend([0x91, 0x91, 0x7f]);
    text(&mut wire, "fixints");
    wire.extend([0xdc, 0x10, 0]);
    wire.extend((0..4096).map(|index| (index % 128) as u8));
    wire
}

fn payload(fields: &[(&str, &[u8])]) -> Vec<u8> {
    let mut wire = vec![0x80 | fields.len() as u8];
    for (name, value) in fields {
        text(&mut wire, name);
        wire.extend(*value);
    }
    wire
}

fn canonical_shape() -> Vec<u8> {
    payload(&[
        ("position", &[0xcd, 1, 2]),
        ("canonical", &every_marker_family()),
        ("original_inputs", &[0x92, 0xc0, 0xa1, b'x']),
    ])
}

#[test]
fn every_chunking_agrees_with_the_slice_digest() {
    let wire = canonical_shape();
    let expected = slice_digest(&wire).unwrap();
    for chunk in [1, 2, 3, 5, 7, 64, 4096, wire.len()] {
        assert_eq!(streamed(&wire, chunk), Ok(expected), "chunk {chunk}");
    }
}

#[test]
fn field_order_is_the_wire_order_under_both_digests() {
    let canonical = every_marker_family();
    let wire = payload(&[
        ("original_inputs", &[0xc0]),
        ("canonical", &canonical),
        ("position", &[0x01]),
    ]);
    assert_eq!(streamed(&wire, 3), Ok(slice_digest(&wire).unwrap()));
}

#[test]
fn refusals_match_the_slice_grammar() {
    let canonical = every_marker_family();
    let mut trailing = canonical_shape();
    trailing.push(0xc0);
    let mut truncated = canonical_shape();
    truncated.pop();
    let mut overlong_children = payload(&[("position", &[0x01]), ("original_inputs", &[0xc0])]);
    overlong_children.extend([0xa9]);
    overlong_children.extend(b"canonical");
    overlong_children.extend([0xdd, 0, 0, 0x10, 0]);
    overlong_children[0] = 0x83;
    let refused: [(&str, Vec<u8>); 8] = [
        ("trailing byte", trailing),
        ("truncated", truncated),
        (
            "missing field",
            payload(&[("position", &[1]), ("canonical", &canonical)]),
        ),
        (
            "duplicate field",
            payload(&[
                ("position", &[1]),
                ("position", &[1]),
                ("canonical", &canonical),
            ]),
        ),
        (
            "unknown field",
            payload(&[
                ("position", &[1]),
                ("canonical", &[0xc0]),
                ("originals", &[0xc0]),
            ]),
        ),
        (
            "table reference",
            payload(&[
                ("position", &[1]),
                ("canonical", &[0xc1, 1]),
                ("original_inputs", &[0xc0]),
            ]),
        ),
        ("children beyond the input", overlong_children),
        (
            "binary field name",
            [
                &[0x83, 0xc4, 8][..],
                b"position",
                &[1],
                &payload(&[("canonical", &[0xc0]), ("original_inputs", &[0xc0])])[1..],
            ]
            .concat(),
        ),
    ];
    for (case, wire) in refused {
        assert!(slice_digest(&wire).is_err(), "slice digest accepted {case}");
        for chunk in [1, 4, wire.len()] {
            assert_eq!(
                streamed(&wire, chunk),
                Err(SHAPE),
                "{case} at chunk {chunk}"
            );
        }
    }
}

#[test]
fn nesting_depth_limit_is_the_cursor_limit() {
    for (depth, accepted) in [(1023, true), (1024, false)] {
        let mut canonical = vec![0x91; depth];
        canonical.push(0x00);
        let wire = payload(&[
            ("position", &[1]),
            ("canonical", &canonical),
            ("original_inputs", &[0xc0]),
        ]);
        assert_eq!(slice_digest(&wire).is_ok(), accepted, "slice at {depth}");
        assert_eq!(streamed(&wire, 2).is_ok(), accepted, "streamed at {depth}");
    }
}

#[test]
fn feeding_beyond_the_declared_length_is_refused() {
    let wire = canonical_shape();
    let mut digest = StreamingPayloadDigest::new(7, 11, wire.len() as u64 - 1);
    assert_eq!(digest.update(&wire), Err(SHAPE));
    let mut short = StreamingPayloadDigest::new(7, 11, wire.len() as u64 + 1);
    short.update(&wire).unwrap();
    assert_eq!(short.finish(), Err(SHAPE));
}

#[test]
fn only_the_encoder_outer_framing_is_canonical_even_with_equal_leaves() {
    let canonical = every_marker_family();
    let fields: [(&str, &[u8]); 3] = [
        ("position", &[0x01]),
        ("canonical", &canonical),
        ("original_inputs", &[0xc0]),
    ];
    let encoded = payload(&fields);
    let mut map16 = vec![0xde, 0, 3];
    map16.extend(&encoded[1..]);
    let mut str8_key = vec![0x83, 0xd9, 8];
    str8_key.extend(&encoded[2..]);
    let cases: [(&str, Vec<u8>, bool); 4] = [
        ("encoder framing", encoded, true),
        (
            "permuted keys",
            payload(&[fields[1], fields[0], fields[2]]),
            false,
        ),
        ("map16 outer map", map16, false),
        ("str8 field name", str8_key, false),
    ];
    for (case, wire, canonical) in cases {
        for chunk in [1, 3, wire.len()] {
            let mut digest = StreamingPayloadDigest::new(7, 11, wire.len() as u64);
            for part in wire.chunks(chunk) {
                digest.update(part).unwrap();
            }
            assert_eq!(
                digest.is_canonical_framing(),
                canonical,
                "{case} at {chunk}"
            );
            assert_eq!(digest.finish(), slice_digest(&wire), "{case} at {chunk}");
        }
    }
}
