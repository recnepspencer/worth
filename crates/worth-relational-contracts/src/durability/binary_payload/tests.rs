use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Framed {
    #[serde(with = "super")]
    payload: Vec<u8>,
    #[serde(with = "super::pages")]
    pages: Vec<Vec<u8>>,
}

#[derive(Serialize)]
struct Derived {
    payload: Vec<u8>,
    pages: Vec<Vec<u8>>,
}

fn high_bytes(length: usize) -> Vec<u8> {
    (0..length).map(|offset| 0x80 | (offset as u8)).collect()
}

#[test]
fn payloads_are_written_as_binary_strings_without_per_byte_framing() {
    let framed = Framed {
        payload: high_bytes(1000),
        pages: vec![high_bytes(300), Vec::new(), high_bytes(70_000)],
    };
    let bytes = rmp_serde::to_vec(&framed).unwrap();
    // fixarray(2) + bin16 header + 1000 bytes + fixarray(3)
    // + bin16 header + 300 + bin8 header + 0 + bin32 header + 70_000.
    assert_eq!(bytes.len(), 1 + 3 + 1000 + 1 + 3 + 300 + 2 + 5 + 70_000);

    let derived = rmp_serde::to_vec(&Derived {
        payload: framed.payload.clone(),
        pages: framed.pages.clone(),
    })
    .unwrap();
    // Every byte at or above 0x80 costs two bytes as a MessagePack integer.
    assert!(derived.len() > 2 * 71_300, "derived {}", derived.len());
}

#[test]
fn binary_payloads_round_trip_exactly() {
    let framed = Framed {
        payload: (0..=255).collect(),
        pages: vec![vec![0, 255, 7], Vec::new(), high_bytes(65_536)],
    };
    for bytes in [
        rmp_serde::to_vec(&framed).unwrap(),
        rmp_serde::to_vec_named(&framed).unwrap(),
    ] {
        assert_eq!(rmp_serde::from_slice::<Framed>(&bytes).unwrap(), framed);
        assert_eq!(
            rmp_serde::from_read::<_, Framed>(bytes.as_slice()).unwrap(),
            framed
        );
    }
}

#[test]
fn an_integer_sequence_payload_is_refused() {
    let derived = rmp_serde::to_vec(&Derived {
        payload: vec![1, 2, 3],
        pages: vec![vec![4]],
    })
    .unwrap();
    assert!(rmp_serde::from_slice::<Framed>(&derived).is_err());
}
