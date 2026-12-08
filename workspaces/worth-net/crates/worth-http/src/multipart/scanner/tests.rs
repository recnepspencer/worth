use super::*;

#[test]
fn arbitrary_frame_splits_preserve_every_payload_byte() {
    for seed in 0..96u64 {
        let boundary = b"repeated-prefix";
        let mut state = seed + 101;
        let mut payload = Vec::new();
        for _ in 0..256 {
            payload.push(random(&mut state) as u8);
        }
        payload.extend_from_slice(b"\r\n--repeated\r\n--repeated-prefix-X\r\n--repeated-prefix--X\r\n--repeated-prefix\r\r");
        let mut wire = b"--repeated-prefix\r\n".to_vec();
        wire.extend_from_slice(&payload);
        wire.extend_from_slice(b"\r\n--repeated-prefix--\r\n");
        let wire = Bytes::from(wire);
        let mut start = 0;
        let mut scanner = Scanner::new(
            || {
                if start == wire.len() {
                    return Ok(None);
                }
                let split = if seed % 3 == 0 {
                    1
                } else {
                    1 + (random(&mut state) % 31) as usize
                };
                let end = (start + split).min(wire.len());
                let slice = wire.slice(start..end);
                start = end;
                Ok(Some(slice))
            },
            boundary,
            wire.len() as u64,
        );
        assert_eq!(scanner.first().unwrap(), Delimiter::Part, "seed {seed}");
        let mut actual = Vec::new();
        assert_eq!(
            scanner
                .part(|bytes| {
                    actual.extend_from_slice(bytes);
                    Ok(())
                })
                .unwrap(),
            Delimiter::Close,
            "seed {seed}"
        );
        scanner.end().unwrap();
        assert_eq!(actual, payload, "seed {seed}");
    }
}

#[test]
fn incomplete_delimiters_and_wire_cap_are_refused() {
    for suffix in [&b""[..], &b"-"[..], &b"--\r"[..]] {
        let wire = Bytes::from([&b"--b\r\nvalue\r\n--b"[..], suffix].concat());
        let mut frame = Some(wire);
        let mut parser = Scanner::new(|| Ok(frame.take()), b"b", 128);
        assert_eq!(parser.first().unwrap(), Delimiter::Part);
        assert_eq!(
            parser.part(|_| Ok(())).unwrap_err().status(),
            http::StatusCode::BAD_REQUEST
        );
    }
    let mut frame = Some(Bytes::from_static(b"--b\r\n"));
    let mut parser = Scanner::new(|| Ok(frame.take()), b"b", 4);
    assert_eq!(
        parser.first().unwrap_err().status(),
        http::StatusCode::PAYLOAD_TOO_LARGE
    );
}

fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
    *state >> 32
}
