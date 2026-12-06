use std::{mem::size_of, ops::Deref, sync::Arc};

const MAX_ARTIFACT_TREE_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::filesystem_media) enum ArtifactTreeRoot {
    Families,
    Staging,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactTreeDirectory {
    pub(in crate::filesystem_media) root: ArtifactTreeRoot,
    pub(in crate::filesystem_media) components: DirectoryComponents,
}

/// Files cloned from an admitted directory share immutable path backing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::filesystem_media) struct DirectoryComponents(Option<Arc<[String]>>);

impl DirectoryComponents {
    pub(super) const SHARED_HEADER_BYTES: usize = 2 * size_of::<usize>();
}

impl Deref for DirectoryComponents {
    type Target = [String];

    fn deref(&self) -> &[String] {
        self.0.as_deref().unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactTreeFile {
    pub(in crate::filesystem_media) directory: ArtifactTreeDirectory,
    pub(in crate::filesystem_media) file_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactTreePathDenial {
    EmptyComponent,
    SpecialComponent,
    EmbeddedSeparator,
    AlternateDataStream,
    NonPortableComponent,
    ReservedDeviceName,
    ExcessiveDepth,
}

impl ArtifactTreeDirectory {
    #[cfg(feature = "recovery-runtime-owner")]
    pub(crate) fn validate_file_component(component: &str) -> Result<(), ArtifactTreePathDenial> {
        validate_component(component)
    }
    /// Retained path backing, excluding the inline directory value.
    pub fn owned_heap_bytes(&self) -> Option<u64> {
        if self.components.is_empty() {
            return Some(0);
        }
        let slots = self
            .components
            .len()
            .checked_mul(size_of::<String>())?
            .checked_add(DirectoryComponents::SHARED_HEADER_BYTES)?;
        self.components
            .iter()
            .try_fold(u64::try_from(slots).ok()?, |total, component| {
                total.checked_add(u64::try_from(component.capacity()).ok()?)
            })
    }

    pub fn families() -> Self {
        Self {
            root: ArtifactTreeRoot::Families,
            components: DirectoryComponents::default(),
        }
    }

    pub fn staging() -> Self {
        Self {
            root: ArtifactTreeRoot::Staging,
            components: DirectoryComponents::default(),
        }
    }

    pub fn child(&self, component: &str) -> Result<Self, ArtifactTreePathDenial> {
        validate_component(component)?;
        if self.components.len() >= MAX_ARTIFACT_TREE_DEPTH {
            return Err(ArtifactTreePathDenial::ExcessiveDepth);
        }
        let mut components = Vec::with_capacity(self.components.len() + 1);
        components.extend(self.components.iter().cloned());
        components.push(component.to_owned());
        Ok(Self {
            root: self.root,
            components: DirectoryComponents(Some(components.into())),
        })
    }

    pub fn file(
        &self,
        component: impl AsRef<str> + Into<String>,
    ) -> Result<ArtifactTreeFile, ArtifactTreePathDenial> {
        validate_component(component.as_ref())?;
        Ok(ArtifactTreeFile {
            directory: self.clone(),
            file_name: component.into(),
        })
    }

    pub(in crate::filesystem_media) fn coordination_key(&self) -> String {
        let mut key = String::with_capacity(self.coordination_key_len());
        self.push_coordination_key(&mut key);
        key
    }

    /// Writes `root[/component]*` into `key` without intermediate strings.
    fn push_coordination_key(&self, key: &mut String) {
        key.push_str(self.root_key());
        for component in self.components.iter() {
            key.push('/');
            key.push_str(component);
        }
    }

    fn coordination_key_len(&self) -> usize {
        self.components
            .iter()
            .fold(self.root_key().len(), |length, component| {
                length + 1 + component.len()
            })
    }

    const fn root_key(&self) -> &'static str {
        match self.root {
            ArtifactTreeRoot::Families => "families",
            ArtifactTreeRoot::Staging => "staging",
        }
    }
}

impl ArtifactTreeFile {
    /// Retained directory and filename backing, excluding the inline file value.
    pub fn owned_heap_bytes(&self) -> Option<u64> {
        self.directory
            .owned_heap_bytes()?
            .checked_add(u64::try_from(self.file_name.capacity()).ok()?)
    }

    /// `directory_key/file_name`, built in one allocation.
    pub(in crate::filesystem_media) fn coordination_key(&self) -> String {
        let mut key =
            String::with_capacity(self.directory.coordination_key_len() + 1 + self.file_name.len());
        self.directory.push_coordination_key(&mut key);
        key.push('/');
        key.push_str(&self.file_name);
        key
    }
}

pub(in crate::filesystem_media) fn validate_component(
    component: &str,
) -> Result<(), ArtifactTreePathDenial> {
    if component.is_empty() {
        return Err(ArtifactTreePathDenial::EmptyComponent);
    }
    if matches!(component, "." | "..") {
        return Err(ArtifactTreePathDenial::SpecialComponent);
    }
    if component.contains(['/', '\\']) {
        return Err(ArtifactTreePathDenial::EmbeddedSeparator);
    }
    if component.contains(':') {
        return Err(ArtifactTreePathDenial::AlternateDataStream);
    }
    if component.ends_with(['.', ' ']) || component.chars().any(char::is_control) {
        return Err(ArtifactTreePathDenial::NonPortableComponent);
    }
    let stem = component.split('.').next().unwrap_or(component);
    if [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ]
    .iter()
    .any(|device| stem.eq_ignore_ascii_case(device))
    {
        return Err(ArtifactTreePathDenial::ReservedDeviceName);
    }
    Ok(())
}

#[cfg(test)]
mod owned_heap_tests {
    use super::ArtifactTreeDirectory;

    #[test]
    fn nested_file_path_charge_includes_owned_component_and_name_backing() {
        let root = ArtifactTreeDirectory::families();
        assert_eq!(root.owned_heap_bytes(), Some(0));
        let nested = root
            .child("records")
            .unwrap()
            .child("segment-manifests")
            .unwrap();
        let file = nested.file("manifest-0000000000000001.frame").unwrap();
        assert!(
            nested.owned_heap_bytes().unwrap()
                >= "records".len() as u64 + "segment-manifests".len() as u64
        );
        let content_lower_bound = 2 * std::mem::size_of::<String>()
            + "records".len()
            + "segment-manifests".len()
            + "manifest-0000000000000001.frame".len();
        assert!(file.owned_heap_bytes().unwrap() >= content_lower_bound as u64);
        assert!(file.owned_heap_bytes().unwrap() > root.owned_heap_bytes().unwrap());
    }
}
