use crate::physical_runtime::durability::ScrubWalSpan;
use worth_store_physical_backend::{ArtifactDirectoryScan, InspectionSourceVersion};
use worth_store_physical_format::{
    integrity::*,
    store_namespace::StableStoreIdentity,
    wal::WalSegmentArtifactIdentity,
    wal_frame::{
        decode_wal_frame_v1_header, WalFrameV1Header, WalFrameV1SealCalculator,
        WAL_FRAME_V1_HEADER_BYTES,
    },
    PhysicalArtifactReadTarget as Target, WalSegmentIdentity,
};

use super::{
    media::{ScrubMedia, Window},
    records::range,
    Advance, IntegrityFinding, ScrubStepDenial as Denial, ScrubStepReport, StepLimit,
};

#[derive(Default)]
pub(super) struct WalWalk {
    selection: WalSelection,
    segment: Option<Segment>,
}

#[derive(Default)]
enum WalSelection {
    #[default]
    UnopenedDirectory,
    Directory(Option<ArtifactDirectoryScan>),
    Live(Option<ScrubWalSpan>),
}

struct Segment {
    identity: WalSegmentIdentity,
    length: u64,
    offset: u64,
    frame: Option<Frame>,
}

struct Frame {
    scope: PhysicalArtifactScope,
    header: WalFrameV1Header,
    seal: WalFrameV1SealCalculator,
    version: Option<InspectionSourceVersion>,
}

const HEADER_BYTES: u64 = WAL_FRAME_V1_HEADER_BYTES as u64;
const MAX_PAYLOAD_WINDOW: u64 = 64 * 1024;

impl WalWalk {
    pub(super) fn live(span: Option<ScrubWalSpan>) -> Self {
        Self {
            selection: WalSelection::Live(span),
            ..Self::default()
        }
    }

    pub(super) fn advance(
        &mut self,
        store: StableStoreIdentity,
        media: &ScrubMedia<'_>,
        limit: &mut StepLimit,
        report: &mut ScrubStepReport,
    ) -> Result<Advance, Denial> {
        if let Some(segment) = &mut self.segment {
            if segment.offset < segment.length {
                return segment.advance(store, media, limit, report);
            }
            self.segment = None;
        }
        let Some((identity, length)) = self.next_segment(media)? else {
            return Ok(Advance::Done);
        };
        let identity = identity.format_identity();
        let target = Target::Wal(identity);
        if length == 0 {
            let scope = PhysicalArtifactScope::wal_frame(store, identity, range(0, HEADER_BYTES));
            reject(report, target, scope, PhysicalDamageCause::Truncated);
        } else {
            self.segment = Some(Segment {
                identity,
                length,
                offset: 0,
                frame: None,
            });
        }
        Ok(Advance::Advanced)
    }
    fn next_segment(
        &mut self,
        media: &ScrubMedia<'_>,
    ) -> Result<Option<(WalSegmentArtifactIdentity, u64)>, Denial> {
        if matches!(self.selection, WalSelection::UnopenedDirectory) {
            self.selection = WalSelection::Directory(media.wal_names()?);
        }
        let names = match (&mut self.selection, media) {
            (WalSelection::Live(span), ScrubMedia::Live(live)) => {
                return live.wal.scrub_wal_segment(span)
            }
            (WalSelection::Directory(names), ScrubMedia::Directory(_)) => names,
            _ => unreachable!("WAL scope and read capability are admitted together"),
        };
        let Some(name) = names.as_mut().and_then(Iterator::next) else {
            return Ok(None);
        };
        let name = name.map_err(Denial::Directory)?;
        let identity = name
            .to_str()
            .and_then(WalSegmentArtifactIdentity::parse)
            .ok_or(Denial::InvalidWalArtifact)?;
        let length = media
            .length(Target::Wal(identity.format_identity()))?
            .ok_or(Denial::SourceChanged)?;
        Ok(Some((identity, length)))
    }
}

impl Segment {
    fn advance(
        &mut self,
        store: StableStoreIdentity,
        media: &ScrubMedia<'_>,
        limit: &mut StepLimit,
        report: &mut ScrubStepReport,
    ) -> Result<Advance, Denial> {
        if self.frame.is_some() {
            return self.payload(media, limit, report);
        }
        let target = Target::Wal(self.identity);
        let Some(header_range) = PhysicalByteRange::new(self.offset, HEADER_BYTES).ok() else {
            return Err(Denial::InvalidWalArtifact);
        };
        let scope = PhysicalArtifactScope::wal_frame(store, self.identity, header_range);
        let (bytes, version) = match media.read(target, scope, header_range, limit, report)? {
            Window::StepFull => return Ok(Advance::StepFull),
            Window::Rejected => {
                self.offset = self.length;
                return Ok(Advance::Advanced);
            }
            Window::Bytes(bytes, version) => (bytes, version),
        };
        let header = (&*bytes).try_into().expect("one complete WAL header");
        match decode_wal_frame_v1_header(header) {
            Ok(decoded) => self.begin_frame(
                report,
                scope,
                decoded,
                WalFrameV1SealCalculator::new(header),
                version,
            ),
            Err(_) => {
                let input = UntrustedPhysicalArtifact::from_bounded_bytes(&bytes);
                let WalFrameIntegrityValidation::Rejected(rejection) =
                    validate_wal_frame(input, scope).0
                else {
                    unreachable!("an invalid header cannot pass full validation");
                };
                report.findings.push(IntegrityFinding {
                    artifact: target,
                    rejection,
                });
                self.offset = self.length;
            }
        }
        Ok(Advance::Advanced)
    }

    fn begin_frame(
        &mut self,
        report: &mut ScrubStepReport,
        header_scope: PhysicalArtifactScope,
        header: WalFrameV1Header,
        seal: WalFrameV1SealCalculator,
        version: Option<InspectionSourceVersion>,
    ) {
        let target = Target::Wal(self.identity);
        let frame_range = HEADER_BYTES
            .checked_add(header.payload_bytes())
            .and_then(|bytes| PhysicalByteRange::new(self.offset, bytes).ok())
            .filter(|range| range.end_exclusive() <= self.length);
        let Some(frame_range) = frame_range else {
            reject(
                report,
                target,
                header_scope,
                PhysicalDamageCause::FramingLengthMismatch,
            );
            self.offset = self.length;
            return;
        };
        let scope = PhysicalArtifactScope::wal_frame(
            header_scope.store_identity(),
            self.identity,
            frame_range,
        );
        self.offset += HEADER_BYTES;
        self.frame = Some(Frame {
            scope,
            header,
            seal,
            version,
        });
    }

    fn payload(
        &mut self,
        media: &ScrubMedia<'_>,
        limit: &mut StepLimit,
        report: &mut ScrubStepReport,
    ) -> Result<Advance, Denial> {
        let frame = self.frame.as_mut().expect("payload follows a header");
        let target = Target::Wal(self.identity);
        let remaining = frame.scope.byte_range().end_exclusive() - self.offset;
        let bytes = remaining.min(MAX_PAYLOAD_WINDOW).min(limit.remaining);
        if bytes == 0 {
            return Ok(Advance::StepFull);
        }
        let read = media.read(
            target,
            frame.scope,
            range(self.offset, bytes),
            limit,
            report,
        )?;
        match read {
            Window::StepFull => return Ok(Advance::StepFull),
            Window::Rejected => {
                self.frame = None;
                self.offset = self.length;
            }
            Window::Bytes(payload, version) => {
                if frame.version.is_none() || frame.version != version {
                    return Err(Denial::SourceChanged);
                }
                frame
                    .seal
                    .update_payload(&payload)
                    .expect("payload is within declared bounds");
                self.offset += bytes;
                if remaining == bytes {
                    self.finish_frame(target, report);
                }
            }
        }
        Ok(Advance::Advanced)
    }

    fn finish_frame(&mut self, target: Target, report: &mut ScrubStepReport) {
        let frame = self.frame.take().expect("finishing an active WAL frame");
        if frame.seal.finish(frame.header).is_err() {
            reject(
                report,
                target,
                frame.scope,
                PhysicalDamageCause::ChecksumMismatch,
            );
        } else if frame.header.identity() != self.identity {
            reject(
                report,
                target,
                frame.scope,
                PhysicalDamageCause::ArtifactIdentityMismatch,
            );
        } else {
            report.wal_frames_verified += 1;
            report.bytes_verified += frame.scope.byte_range().length();
        }
    }
}

fn reject(
    report: &mut ScrubStepReport,
    artifact: Target,
    scope: PhysicalArtifactScope,
    cause: PhysicalDamageCause,
) {
    report.findings.push(IntegrityFinding {
        artifact,
        rejection: PhysicalIntegrityRejection::Damaged(PhysicalDamageLocalization::new(
            scope,
            cause,
            scope.byte_range(),
            None,
            PhysicalBlastRadius::CanonicalFrame,
        )),
    });
}
