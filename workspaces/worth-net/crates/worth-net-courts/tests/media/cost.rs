use std::{
    convert::Infallible,
    io::{self, Read},
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use bytes::Bytes;
use http::{header, StatusCode};
use http_body::{Body, Frame};
use http_body_util::BodyExt;
use tokio::net::TcpStream;
use worth_query_host::facade::blobs::BlobPutOptions;

use crate::{
    allocations::Peak,
    media::{content_type, listen, settled},
    wire::{request, Client},
    world::media::{self, AssetRow, ChangeAsset},
};

use super::multipart::{command, END, START_COMMAND, START_FILE};

const SIZE: u64 = 256 << 20;
const WINDOW: usize = 256 << 10;
const H2_DATA_FRAME: usize = 16 << 10;

#[tokio::test]
#[ignore = "run alone in release to measure the complete Directory upload"]
async fn directory_multipart_memory_is_bounded_and_the_asset_survives_cold_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let home = media::open(Some(directory.path()));
    let server = media::server(home, Default::default());
    let listener = listen(&server).await;
    let peer = TcpStream::connect(listener.local_addr()).await.unwrap();
    let mut client = Client::upload_h2(peer).await.unwrap();

    let mut json = command(false);
    json.push_str(&" ".repeat(2048 - json.len()));
    let prefix = std::iter::once(Bytes::from_static(START_FILE));
    let payload = (0..SIZE).step_by(H2_DATA_FRAME).map(|offset| {
        Bytes::from(
            (offset..offset + H2_DATA_FRAME as u64)
                .map(byte)
                .collect::<Vec<_>>(),
        )
    });
    let suffix = [
        Bytes::from_static(START_COMMAND),
        Bytes::from(json),
        Bytes::from_static(END),
    ];
    let parts = prefix.chain(payload).chain(suffix);
    let body = Frames(parts).boxed();
    let mut req = request("POST", "/assets", Some("writer"), "");
    content_type(&mut req);
    let length =
        SIZE + START_FILE.len() as u64 + START_COMMAND.len() as u64 + 2048 + END.len() as u64;
    req.headers_mut()
        .insert(header::CONTENT_LENGTH, length.to_string().parse().unwrap());
    *req.body_mut() = body;

    let peak = Peak::start();
    let response = client.send(req).await.unwrap();
    settled(&server).await;
    let full_peak = peak.finish();
    assert_eq!(response.code, StatusCode::CREATED, "{response:?}");
    assert!(response.headers.contains_key("x-worth-commit"));
    drop(client);
    server
        .handle()
        .graceful_shutdown(Duration::from_secs(20))
        .await
        .unwrap();
    drop(listener);

    let reopened = media::open(Some(directory.path()));
    let owner = media::owner(&reopened);
    owner
        .with_session(|session| {
            let mut reader = session
                .blobs()
                .open_field_read((AssetRow::COL.document, 1), AssetRow::COL.asset)
                .unwrap();
            assert_eq!(reader.reference().byte_len(), SIZE);
            let mut scratch = vec![0; WINDOW];
            for first in (0..SIZE).step_by(WINDOW) {
                reader.read_exact(&mut scratch).unwrap();
                assert!(scratch
                    .iter()
                    .copied()
                    .eq((first..first + WINDOW as u64).map(byte)));
            }
        })
        .unwrap();

    let baseline_dir = tempfile::tempdir().unwrap();
    let baseline = media::open(Some(baseline_dir.path()));
    let owner = media::owner(&baseline);
    let peak = Peak::start();
    owner
        .with_session(|session| {
            let mut writer = session
                .blobs()
                .begin_stage(BlobPutOptions::default())
                .unwrap();
            assert_eq!(writer.copy_from_reader(&mut Pattern(0)).unwrap(), SIZE);
            let staged = writer.finish().unwrap();
            let commit = session
                .run(ChangeAsset {
                    document: 1,
                    revision: 41,
                    staging: Some(staged.id().object_bytes()),
                    refuse: false,
                })
                .unwrap();
            assert_eq!(commit.receipt().attached_blobs().len(), 1);
        })
        .unwrap();
    let store_peak = peak.finish();
    let transport_increment = full_peak.saturating_sub(store_peak);
    println!("full upload peak increase {full_peak} B, Store-only peak increase {store_peak} B, paired transport increment {transport_increment} B");
    assert!(full_peak >= WINDOW as u64 && store_peak >= WINDOW as u64);
    // Apply the transport budget to the paired comparison. The wire run
    // includes the fixture client, and both runs include Directory staging.
    assert!(
        transport_increment <= 4 << 20,
        "transport increment {transport_increment} B"
    );
}

fn byte(offset: u64) -> u8 {
    let mixed = (offset ^ (offset >> 12) ^ (offset >> 23)).wrapping_mul(0xe74b19);
    (mixed ^ (mixed >> 37)) as u8
}

struct Frames<I>(I);
impl<I: Iterator<Item = Bytes> + Unpin> Body for Frames<I> {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.0.next().map(|bytes| Ok(Frame::data(bytes))))
    }
}

struct Pattern(u64);
impl Read for Pattern {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let count = (SIZE - self.0).min(out.len() as u64) as usize;
        for (slot, offset) in out[..count].iter_mut().zip(self.0..) {
            *slot = byte(offset);
        }
        self.0 += count as u64;
        Ok(count)
    }
}
