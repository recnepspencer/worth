use worth_store_physical_format::{
    integrity::*, store_namespace::StableStoreIdentity, BootstrapCatalog,
    CurrentPhysicalRecordPlacement, DurableExtentRecordPlacement, ManifestBlockReference,
    PhysicalArtifactReadTarget as Target, PhysicalRecordFormatDeclaration as Format,
    PhysicalTreeIdentity, RecordArtifactFile as File, RecordSegmentPageManifestEntry,
    RootRoutingBlockScopeIdentity, SegmentManifestBlockReference,
    SegmentMembershipBlockScopeIdentity, BOOTSTRAP_CATALOG_BYTES,
    MAXIMUM_ROOT_MANIFEST_FRAME_BYTES,
};

use super::{
    extent::ExtentWalk,
    media::{ScrubMedia, Window},
    Advance, IntegrityFinding, ScrubStepDenial as Denial, ScrubStepReport, StepLimit,
};

pub(super) struct RecordWalk {
    format: Option<Format>,
    pending: Vec<RecordWindow>,
    extent: Option<ExtentWalk>,
}

#[derive(Clone, Copy)]
enum RecordWindow {
    Catalog,
    Root(u64),
    Routes(PhysicalTreeIdentity, ManifestBlockReference),
    Membership(PhysicalTreeIdentity, SegmentManifestBlockReference),
    Page(RecordSegmentPageManifestEntry),
    Extent(DurableExtentRecordPlacement),
}

impl RecordWalk {
    pub(super) fn from_catalog() -> Self {
        Self {
            format: None,
            pending: vec![RecordWindow::Catalog],
            extent: None,
        }
    }

    pub(super) fn at_root(format: Format, root: u64) -> Self {
        Self {
            format: Some(format),
            pending: vec![RecordWindow::Root(root)],
            extent: None,
        }
    }

    pub(super) fn done(&self) -> bool {
        self.extent.is_none() && self.pending.is_empty()
    }

    pub(super) fn advance(
        &mut self,
        store: StableStoreIdentity,
        media: &ScrubMedia<'_>,
        limit: &mut StepLimit,
        report: &mut ScrubStepReport,
    ) -> Result<Advance, Denial> {
        if let Some(extent) = &mut self.extent {
            return match extent.advance(store, media, limit, report)? {
                Advance::Done => {
                    self.extent = None;
                    Ok(Advance::Advanced)
                }
                advance => Ok(advance),
            };
        }
        let job = *self.pending.last().expect("nonempty record walk");
        let format = self.format.unwrap_or_else(default_format);
        let (target, scope) = job.scope(store, format, media)?;
        match media.read(target, scope, scope.byte_range(), limit, report)? {
            Window::StepFull => return Ok(Advance::StepFull),
            Window::Rejected => {
                self.pending.pop();
            }
            Window::Bytes(bytes, _) => {
                self.pending.pop();
                self.inspect(job, target, scope, &bytes, report)?;
            }
        }
        Ok(Advance::Advanced)
    }

    fn inspect(
        &mut self,
        job: RecordWindow,
        target: Target,
        scope: PhysicalArtifactScope,
        bytes: &[u8],
        report: &mut ScrubStepReport,
    ) -> Result<(), Denial> {
        let input = UntrustedPhysicalArtifact::from_bounded_bytes(bytes);
        let rejection = match job {
            RecordWindow::Catalog => {
                let catalog =
                    BootstrapCatalog::decode(bytes).map_err(|_| Denial::InvalidCatalog)?;
                if catalog.store_identity() != scope.store_identity() {
                    return Err(Denial::InvalidCatalog);
                }
                self.format = Some(catalog.format());
                self.pending.push(RecordWindow::Root(
                    catalog.current_root().generation().get(),
                ));
                None
            }
            RecordWindow::Root(_) => self.inspect_root(input, scope)?,
            RecordWindow::Routes(tree, _) => self.inspect_routes(tree, input, scope),
            RecordWindow::Membership(tree, _) => self.inspect_membership(tree, input, scope),
            RecordWindow::Page(_) => match validate_inline_page(input, scope).0 {
                InlinePageIntegrityValidation::Intact(_) => {
                    report.pages_verified += 1;
                    None
                }
                InlinePageIntegrityValidation::Rejected(rejection) => Some(rejection),
            },
            RecordWindow::Extent(placement) => match validate_extent_manifest(input, scope).0 {
                ExtentManifestIntegrityValidation::Intact(manifest) => {
                    self.extent = Some(ExtentWalk::new(placement, &manifest, bytes)?);
                    None
                }
                ExtentManifestIntegrityValidation::Rejected(rejection) => Some(rejection),
            },
        };
        if let Some(rejection) = rejection {
            report.findings.push(IntegrityFinding {
                artifact: target,
                rejection,
            });
        } else {
            report.bytes_verified += scope.byte_range().length();
        }
        Ok(())
    }

    fn inspect_root(
        &mut self,
        input: UntrustedPhysicalArtifact<'_>,
        scope: PhysicalArtifactScope,
    ) -> Result<Option<PhysicalIntegrityRejection>, Denial> {
        let root = match validate_root_manifest(input, scope).0 {
            RootManifestIntegrityValidation::Intact(root) => root,
            RootManifestIntegrityValidation::Rejected(rejection) => return Ok(Some(rejection)),
        };
        let tree = PhysicalTreeIdentity::new(root.tree_identity()).ok_or(Denial::InvalidCatalog)?;
        if let Some(reference) = root.routing_root() {
            check_tree_depth(reference.level())?;
            self.pending.push(RecordWindow::Routes(tree, reference));
        }
        if let Some(reference) = root.segment_root() {
            check_tree_depth(reference.level())?;
            self.pending.push(RecordWindow::Membership(tree, reference));
        }
        Ok(None)
    }

    fn inspect_routes(
        &mut self,
        tree: PhysicalTreeIdentity,
        input: UntrustedPhysicalArtifact<'_>,
        scope: PhysicalArtifactScope,
    ) -> Option<PhysicalIntegrityRejection> {
        let block = match validate_root_routing_block(input, scope).0 {
            RootRoutingBlockIntegrityValidation::Intact(block) => block,
            RootRoutingBlockIntegrityValidation::Rejected(rejection) => return Some(rejection),
        };
        self.pending.extend(
            block
                .children()
                .into_iter()
                .flatten()
                .rev()
                .map(|&child| RecordWindow::Routes(tree, child)),
        );
        self.pending.extend(
            block
                .entries()
                .into_iter()
                .flatten()
                .rev()
                .filter_map(|&placement| match placement {
                    CurrentPhysicalRecordPlacement::Extent(extent) => {
                        Some(RecordWindow::Extent(extent))
                    }
                    CurrentPhysicalRecordPlacement::Inline(_) => None,
                }),
        );
        None
    }

    fn inspect_membership(
        &mut self,
        tree: PhysicalTreeIdentity,
        input: UntrustedPhysicalArtifact<'_>,
        scope: PhysicalArtifactScope,
    ) -> Option<PhysicalIntegrityRejection> {
        let block = match validate_segment_membership_block(input, scope).0 {
            SegmentMembershipBlockIntegrityValidation::Intact(block) => block,
            SegmentMembershipBlockIntegrityValidation::Rejected(rejection) => {
                return Some(rejection)
            }
        };
        self.pending.extend(
            block
                .children()
                .into_iter()
                .flatten()
                .rev()
                .map(|&child| RecordWindow::Membership(tree, child)),
        );
        self.pending.extend(
            block
                .entries()
                .into_iter()
                .flatten()
                .rev()
                .map(|&entry| RecordWindow::Page(entry)),
        );
        None
    }
}

impl RecordWindow {
    fn scope(
        self,
        store: StableStoreIdentity,
        format: Format,
        media: &ScrubMedia<'_>,
    ) -> Result<(Target, PhysicalArtifactScope), Denial> {
        let page_bytes = u64::from(format.page_size().bytes());
        let (file, scope) = match self {
            Self::Catalog => (
                File::BootstrapCatalog,
                PhysicalArtifactScope::bootstrap_catalog(
                    store,
                    format,
                    range(0, BOOTSTRAP_CATALOG_BYTES as u64),
                ),
            ),
            Self::Root(generation) => {
                let file = File::RootManifest { generation };
                let range = metadata_range(media, file, MAXIMUM_ROOT_MANIFEST_FRAME_BYTES as u64)?;
                let scope = PhysicalArtifactScope::root_manifest(store, format, generation, range)
                    .map_err(|_| Denial::InvalidCatalog)?;
                (file, scope)
            }
            Self::Routes(tree, reference) => {
                let file = File::RootRoutingBlock {
                    generation: reference.generation(),
                    block: reference.block(),
                };
                let scope = PhysicalArtifactScope::root_routing_block(
                    store,
                    format,
                    RootRoutingBlockScopeIdentity::new(tree, reference),
                    metadata_range(media, file, page_bytes)?,
                );
                (file, scope)
            }
            Self::Membership(tree, reference) => {
                let file = File::SegmentMembershipBlock {
                    generation: reference.generation(),
                    block: reference.block(),
                };
                let scope = PhysicalArtifactScope::segment_membership_block(
                    store,
                    format,
                    SegmentMembershipBlockScopeIdentity::new(tree, reference),
                    metadata_range(media, file, page_bytes)?,
                );
                (file, scope)
            }
            Self::Page(entry) => (
                File::Segment {
                    segment: entry.page_cell().segment_id().get(),
                    generation: entry.data_generation(),
                },
                PhysicalArtifactScope::inline_page(
                    store,
                    format,
                    entry.page_cell(),
                    range(u64::from(entry.frame_index()) * page_bytes, page_bytes),
                ),
            ),
            Self::Extent(placement) => {
                return Ok(ExtentWalk::manifest_scope(store, format, placement))
            }
        };
        Ok((Target::Record(file), scope))
    }
}

fn metadata_range(
    media: &ScrubMedia<'_>,
    file: File,
    ceiling: u64,
) -> Result<PhysicalByteRange, Denial> {
    // An absent or empty artifact still has an expected nonempty header.
    let bytes = media.length(Target::Record(file))?.unwrap_or(0).max(1);
    if bytes > ceiling {
        return Err(Denial::InvalidArtifactLength { bytes });
    }
    Ok(range(0, bytes))
}

pub(super) fn range(offset: u64, bytes: u64) -> PhysicalByteRange {
    PhysicalByteRange::new(offset, bytes).expect("admitted physical coordinates are representable")
}

fn default_format() -> Format {
    Format::builder().admit().expect("default physical format")
}

fn check_tree_depth(level: u16) -> Result<(), Denial> {
    // A selected tree over the u64 record and page ordinals has at most
    // 64 branch levels. Each validated child must be one level below its parent.
    if level > 64 {
        return Err(Denial::InvalidCatalog);
    }
    Ok(())
}
