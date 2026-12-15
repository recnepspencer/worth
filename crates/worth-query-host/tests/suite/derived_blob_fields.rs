//! A producer attaches typed blob content to the rows it emits: the row
//! and its log record hold only the reference, the content lands in the
//! blob store with the commit, and downstream producers and snapshot
//! readers read it back typed and disclosed as the field is.

mod disclosure;
mod previews;
mod reachability;
mod reopen;
mod type_safety;

use std::io::Read;

use super::fixture::{config, principal, EDITOR};
use worth_query_decl::{
    decode_admitted, encode_column, worth_program, BlobField, BranchAuthorization, DecodeBudget,
    EntityRef, RebacPolicy, WorthAction, WorthBinaryValue, WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, BlobReader, Committed, Emit, Error, Home, HomeConfig, InlineBytes, Media,
    PinnedSnapshot, RamDisk, RamMedia, Run, Session, Unproduced,
};

/// What a scene renders: `frames` frames of `size` bytes from `seed`.
/// Only its album reads `salt`.
#[derive(Clone, WorthSchema)]
#[worth(entity = "render.scene")]
pub struct Scene {
    pub frames: u64,
    pub size: u64,
    pub seed: u64,
    pub salt: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "render.frame")]
pub struct Frame {
    pub number: u64,
    pub image: Option<BlobField<Picture>>,
    #[worth(sensitive)]
    pub mask: Option<BlobField<Picture>>,
}

/// Raw pixels, one item however many there are.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "render.picture")]
pub struct Picture {
    pub pixels: InlineBytes,
}

/// A scene shows each frame its render emitted.
#[derive(WorthSchema)]
#[worth(relation = "render.shows", from = Scene, to = Frame)]
pub struct Shows;

#[derive(WorthQuery)]
#[worth(query = "render.frames", from = Frame, public, order_by(number))]
pub struct Frames;

/// Emits a scene's frames, each with its image and mask attached.
#[derive(WorthProducer)]
#[worth(producer = "render.render", evaluation = fresh, output = u64, reads(Scene), required, emits(Frame, Shows))]
pub struct Render;

/// A frame's digest, read from the image its scene's render emitted. It
/// reads the sensitive mask too, so it discloses as the mask does.
#[derive(WorthProducer)]
#[worth(producer = "render.digest", evaluation = fresh, output = u64, reads(Frame), required)]
pub struct Digest;

/// A scene's salt plus the digest of every image it shows.
#[derive(WorthProducer)]
#[worth(producer = "render.album", evaluation = fresh, output = u64, reads(Scene, Frame), required)]
pub struct Album;

#[derive(WorthAction)]
#[worth(action = "render.edit", writes(Scene))]
pub struct Edit {}

worth_program! {
    pub struct Studio;
    name: "render.studio",
    entities: [Scene, Frame],
    relations: [Shows],
    actions: [Edit],
    producers: [Render, Digest, Album],
    queries: [Frames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// One mebibyte.
pub const MIB: u64 = 1 << 20;
/// A frame larger than the largest log frame payload (16 MiB).
pub const LARGE: u64 = 20 * MIB;
/// A seed the digest refuses, after the render staged its blobs.
pub const REFUSED: u64 = 13;

/// `size` bytes no two seeds or frames share.
pub fn picture(seed: u64, frame: u64, size: u64) -> Picture {
    let pixels = (0..size)
        .map(|at| u8::try_from((at * 7 + seed * 31 + frame * 131) % 251).unwrap())
        .collect::<Vec<_>>();
    Picture {
        pixels: InlineBytes::try_new(pixels).unwrap(),
    }
}

/// A digest every byte and its position feed.
pub fn digest(picture: &Picture) -> u64 {
    (picture.pixels.as_bytes().iter()).fold(0xcbf2_9ce4_8422_2325, |at, byte| {
        (at ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub fn open(media: impl Media + 'static, config: HomeConfig) -> Home<Studio> {
    Home::<Studio>::builder(media, config)
        .produce_rows::<Render, Scene>(|reads, id, rows| {
            let frames = reads.field(id, Scene::FRAMES)?;
            let (size, seed) = (reads.field(id, Scene::SIZE)?, reads.field(id, Scene::SEED)?);
            for number in 0..frames {
                let row = Frame {
                    number,
                    image: None,
                    mask: None,
                };
                let slot = rows.put(&number.to_be_bytes(), row)?;
                rows.attach_blob(&slot, Frame::IMAGE, &picture(seed, number, size))?;
                rows.attach_blob(&slot, Frame::MASK, &picture(seed + 1, number, 64))?;
                rows.link::<Shows>(id.into(), slot.into())?;
            }
            Ok(frames)
        })
        .produce::<Digest, Frame>(|reads, id| {
            reads
                .blob(id, Frame::MASK)?
                .ok_or_else(|| Unproduced::refused("no mask"))?;
            let image = reads.blob(id, Frame::IMAGE)?;
            let image = image.ok_or_else(|| Unproduced::refused("a frame without an image"))?;
            match digest(&image) {
                _ if image.pixels.as_bytes().first() == Some(&refused_first()) => {
                    Err(Unproduced::refused("a refused seed"))
                }
                value => Ok(value),
            }
        })
        .produce::<Album, Scene>(|reads, id| {
            let mut album = reads.field(id, Scene::SALT)?;
            for frame in reads.neighbors::<Shows>(id)? {
                let image = reads.blob(frame, Frame::IMAGE)?;
                album = album.wrapping_add(image.as_ref().map_or(0, digest));
            }
            Ok(album)
        })
        .open()
        .unwrap()
        .0
}

/// The first pixel of frame 0 of the refused seed.
fn refused_first() -> u8 {
    picture(REFUSED, 0, 1).pixels.as_bytes()[0]
}

pub fn scene(frames: u64, size: u64, seed: u64) -> Scene {
    Scene {
        frames,
        size,
        seed,
        salt: 0,
    }
}

pub fn start(disk: &RamDisk) -> (Home<Studio>, Session<Studio>) {
    let home = open(RamMedia::new(disk), config());
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, session)
}

pub fn insert(session: &Session<Studio>, scene: Scene) -> Result<EntityRef<Scene>, Error> {
    act(session, |d| d.insert(scene.clone())).map(|(id, _)| id)
}

pub fn act<T>(
    session: &Session<Studio>,
    write: impl FnMut(&mut worth_query_host::Draft<'_, Studio, Edit>) -> Result<T, Error>,
) -> Result<(T, Committed), Error> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, write)
        .and_then(Acted::executed)
}

pub fn frames(pin: &PinnedSnapshot<Studio>) -> Vec<EntityRef<Frame>> {
    let rows = pin.query(Frames).unwrap();
    rows.rows().iter().map(|r| r.id().unwrap()).collect()
}

pub fn read_out(mut reader: BlobReader) -> Vec<u8> {
    let mut read = Vec::new();
    reader.read_to_end(&mut read).unwrap();
    read
}

/// The picture frame `id`'s `image` holds, as a snapshot opens it.
pub fn image(pin: &PinnedSnapshot<Studio>, id: EntityRef<Frame>) -> Option<Picture> {
    let bytes = read_out(pin.open_blob(id, Frame::IMAGE).unwrap()?);
    Some(decode_admitted(&bytes, DecodeBudget::STORED).unwrap())
}

#[test]
fn a_twenty_mebibyte_emitted_blob_commits_reopens_and_recovers_byte_identical() {
    let disk = RamDisk::new();
    let (home, session) = start(&disk);
    act(&session, |d| d.insert(scene(1, LARGE, 5))).unwrap();
    let expected = picture(5, 0, LARGE);
    let pin = session.pin().unwrap();
    let [frame] = frames(&pin)[..] else {
        panic!("one frame")
    };
    // The row holds only the reference, so the commit's log record stays
    // far below the 16 MiB one log frame may carry.
    let held = pin.view(frame).unwrap().image.unwrap();
    let encoded = encode_column(&expected).unwrap();
    assert_eq!(
        held.blob().length(),
        u64::try_from(encoded.as_bytes().len()).unwrap()
    );
    assert_eq!(image(&pin, frame), Some(expected.clone()));
    assert_eq!(
        pin.produced::<Digest, _>(frame).unwrap(),
        Some(digest(&expected))
    );
    let who = session.principal();
    drop((pin, session, home));

    let home = open(RamMedia::new(&disk), config());
    let session = home.session(who).unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(pin.view(frame).unwrap().image, Some(held));
    assert_eq!(image(&pin, frame), Some(expected.clone()));
    // A commit after reopen re-settles the render without restoring it.
    insert(&session, scene(1, 8, 6)).unwrap();
    drop((pin, session, home));

    disk.crash();
    let home = open(RamMedia::new(&disk), config());
    let session = home.session(who).unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(frames(&pin).len(), 2);
    assert_eq!(image(&pin, frame), Some(expected.clone()));
    assert_eq!(
        pin.produced::<Digest, _>(frame).unwrap(),
        Some(digest(&expected))
    );
}

#[test]
fn a_downstream_producer_reads_the_blob_its_upstream_emitted_and_follows_it() {
    let (_home, session) = start(&RamDisk::new());
    let id = insert(&session, scene(2, 5000, 1)).unwrap();
    let pin = session.pin().unwrap();
    let ids = frames(&pin);
    for (number, frame) in (0..).zip(&ids) {
        let expected = digest(&picture(1, number, 5000));
        assert_eq!(pin.produced::<Digest, _>(*frame).unwrap(), Some(expected));
    }
    act(&session, |d| d.set(id, Scene::SEED, 2)).unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(frames(&pin), ids);
    for (number, frame) in (0..).zip(&ids) {
        let expected = picture(2, number, 5000);
        assert_eq!(image(&pin, *frame), Some(expected.clone()));
        assert_eq!(
            pin.produced::<Digest, _>(*frame).unwrap(),
            Some(digest(&expected))
        );
    }
}

#[test]
fn a_blob_attached_twice_or_to_a_foreign_slot_refuses_the_commit() {
    let disk = RamDisk::new();
    let home = Home::<Studio>::builder(RamMedia::new(&disk), config())
        .produce_rows::<Render, Scene>(|_, _, rows| {
            let slot = rows.put(
                b"a",
                Frame {
                    number: 0,
                    image: None,
                    mask: None,
                },
            )?;
            rows.attach_blob(&slot, Frame::IMAGE, &picture(0, 0, 4))?;
            let twice = rows.attach_blob(&slot, Frame::IMAGE, &picture(0, 0, 5));
            assert!(twice.is_err());
            Ok(1)
        })
        .produce::<Digest, Frame>(|_, _| Ok(0))
        .produce::<Album, Scene>(|_, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    assert!(matches!(
        insert(&session, scene(1, 4, 0)),
        Err(Error::ProducerRefused { .. })
    ));
    assert!(frames(&session.pin().unwrap()).is_empty());
}
