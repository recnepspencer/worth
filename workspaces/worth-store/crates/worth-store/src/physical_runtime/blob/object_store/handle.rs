use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

use super::super::{DirectoryBlobReader, DirectoryBlobStore, DirectoryBlobWriteSession};
use super::{
    BlobError, BlobHead, BlobKey, BlobListPage, BlobNamespace, BlobPutOptions, BlobReclaimReport,
    MemoryBlobReader, MemoryBlobStore, MemoryBlobWriteSession,
};

/// The same named object operations on either Home backing.
pub struct BlobStore<'home> {
    backing: BlobBacking<'home>,
    namespaces: NamespaceAccess,
}

enum BlobBacking<'home> {
    Directory(DirectoryBlobStore<'home>),
    Memory(&'home MemoryBlobStore),
}

enum NamespaceAccess {
    All,
    Application,
    RelationalStaging,
    QueryOutputs,
    None,
}

impl<'home> BlobStore<'home> {
    pub fn directory(store: DirectoryBlobStore<'home>) -> Self {
        Self {
            backing: BlobBacking::Directory(store),
            namespaces: NamespaceAccess::All,
        }
    }

    pub fn memory(store: &'home MemoryBlobStore) -> Self {
        Self {
            backing: BlobBacking::Memory(store),
            namespaces: NamespaceAccess::All,
        }
    }

    /// Limits this handle to application-owned namespaces.
    pub fn for_application(mut self) -> Self {
        self.namespaces = match self.namespaces {
            NamespaceAccess::All | NamespaceAccess::Application => NamespaceAccess::Application,
            NamespaceAccess::RelationalStaging
            | NamespaceAccess::QueryOutputs
            | NamespaceAccess::None => NamespaceAccess::None,
        };
        self
    }

    /// Narrows an unrestricted Store handle to the governed staging namespace.
    #[doc(hidden)]
    pub fn for_relational_staging(mut self) -> Result<Self, BlobError> {
        if !matches!(self.namespaces, NamespaceAccess::All) {
            return Err(BlobError::ReservedNamespace);
        }
        self.namespaces = NamespaceAccess::RelationalStaging;
        Ok(self)
    }

    /// Narrows an unrestricted Home handle to its query output namespace.
    #[doc(hidden)]
    pub fn for_query_outputs(mut self) -> Self {
        self.namespaces = match self.namespaces {
            NamespaceAccess::All | NamespaceAccess::QueryOutputs => NamespaceAccess::QueryOutputs,
            _ => NamespaceAccess::None,
        };
        self
    }

    pub fn put(
        &self,
        namespace: &BlobNamespace,
        key: &BlobKey,
        bytes: &[u8],
        options: BlobPutOptions,
    ) -> Result<BlobHead, BlobError> {
        let mut upload = self.begin_put(namespace, key, options)?;
        upload.write_chunk(bytes)?;
        upload.commit()
    }

    pub fn begin_put(
        &self,
        namespace: &BlobNamespace,
        key: &BlobKey,
        options: BlobPutOptions,
    ) -> Result<BlobWriteSession<'home>, BlobError> {
        self.admit_namespace(namespace)?;
        match &self.backing {
            BlobBacking::Directory(store) => store
                .begin_put(namespace, key, options)
                .map(BlobWriteSession::Directory),
            BlobBacking::Memory(store) => store
                .begin_put(namespace, key, options)
                .map(BlobWriteSession::Memory),
        }
    }

    pub fn head(
        &self,
        namespace: &BlobNamespace,
        key: &BlobKey,
    ) -> Result<Option<BlobHead>, BlobError> {
        self.admit_namespace(namespace)?;
        match &self.backing {
            BlobBacking::Directory(store) => store.head(namespace, key),
            BlobBacking::Memory(store) => store.head(namespace, key),
        }
    }

    pub fn open_read(
        &self,
        namespace: &BlobNamespace,
        key: &BlobKey,
    ) -> Result<Option<BlobReader<'home>>, BlobError> {
        self.admit_namespace(namespace)?;
        match &self.backing {
            BlobBacking::Directory(store) => {
                Ok(store.open_read(namespace, key)?.map(BlobReader::Directory))
            }
            BlobBacking::Memory(store) => {
                Ok(store.open_read(namespace, key)?.map(BlobReader::Memory))
            }
        }
    }

    pub fn list_prefix(
        &self,
        namespace: &BlobNamespace,
        prefix: &str,
        after: Option<&BlobKey>,
        limit: usize,
    ) -> Result<BlobListPage, BlobError> {
        self.admit_namespace(namespace)?;
        match &self.backing {
            BlobBacking::Directory(store) => store.list_prefix(namespace, prefix, after, limit),
            BlobBacking::Memory(store) => store.list_prefix(namespace, prefix, after, limit),
        }
    }

    pub fn delete(&self, namespace: &BlobNamespace, key: &BlobKey) -> Result<bool, BlobError> {
        self.admit_namespace(namespace)?;
        match &self.backing {
            BlobBacking::Directory(store) => store.delete(namespace, key),
            BlobBacking::Memory(store) => store.delete(namespace, key),
        }
    }

    pub fn reclaim_unreferenced(&self, max_steps: usize) -> Result<BlobReclaimReport, BlobError> {
        match &self.backing {
            BlobBacking::Directory(store) => store.reclaim_unreferenced(max_steps),
            BlobBacking::Memory(store) => store.reclaim_unreferenced(max_steps),
        }
    }

    fn admit_namespace(&self, namespace: &BlobNamespace) -> Result<(), BlobError> {
        let admitted = match self.namespaces {
            NamespaceAccess::All => true,
            NamespaceAccess::Application => !namespace.as_str().starts_with("_worth."),
            NamespaceAccess::RelationalStaging => namespace.as_str() == "_worth.staged",
            NamespaceAccess::QueryOutputs => namespace.as_str() == "_worth.query-outputs",
            NamespaceAccess::None => false,
        };
        admitted.then_some(()).ok_or(BlobError::ReservedNamespace)
    }
}

/// A streaming upload. Commit selects the new object; dropping the session
/// leaves its unpublished chunks eligible for reclamation.
#[must_use = "commit or abort the upload"]
pub enum BlobWriteSession<'home> {
    Directory(DirectoryBlobWriteSession<'home>),
    Memory(MemoryBlobWriteSession<'home>),
}

impl BlobWriteSession<'_> {
    pub fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), BlobError> {
        match self {
            Self::Directory(upload) => upload.write_chunk(bytes),
            Self::Memory(upload) => upload.write_chunk(bytes),
        }
    }

    pub fn copy_from_reader<R: Read>(&mut self, source: &mut R) -> Result<u64, BlobError> {
        match self {
            Self::Directory(upload) => upload.copy_from_reader(source),
            Self::Memory(upload) => upload.copy_from_reader(source),
        }
    }

    pub fn commit(self) -> Result<BlobHead, BlobError> {
        match self {
            Self::Directory(upload) => upload.commit(),
            Self::Memory(upload) => upload.commit(),
        }
    }

    pub fn abort(self) -> Result<(), BlobError> {
        match self {
            Self::Directory(upload) => upload.abort(),
            Self::Memory(upload) => upload.abort(),
        }
    }
}

/// A protected reader of the version selected when opened.
pub enum BlobReader<'home> {
    Directory(DirectoryBlobReader<'home>),
    Memory(MemoryBlobReader),
}

impl BlobReader<'_> {
    pub fn head(&self) -> &BlobHead {
        match self {
            Self::Directory(reader) => reader.head(),
            Self::Memory(reader) => reader.head(),
        }
    }

    pub fn read_range(&mut self, range: Range<u64>, bytes: &mut [u8]) -> Result<usize, BlobError> {
        match self {
            Self::Directory(reader) => reader.read_range(range, bytes),
            Self::Memory(reader) => reader.read_range(range, bytes),
        }
    }
}

impl Read for BlobReader<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Directory(reader) => reader.read(bytes),
            Self::Memory(reader) => reader.read(bytes),
        }
    }
}

impl Seek for BlobReader<'_> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        match self {
            Self::Directory(reader) => reader.seek(from),
            Self::Memory(reader) => reader.seek(from),
        }
    }
}
