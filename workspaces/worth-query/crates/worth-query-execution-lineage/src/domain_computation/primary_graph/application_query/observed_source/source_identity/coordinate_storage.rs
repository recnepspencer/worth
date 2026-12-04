//! Storage for exact Source coordinates, with room for one common scalar read.
use super::{
    material_storage::CoordinateMeanings, WorthQueryObservedSourceCoordinate,
    WorthQueryObservedSourceMeaningRegistryState,
};

impl WorthQueryObservedSourceMeaningRegistryState {
    pub(super) fn coordinate_count(&self) -> usize {
        self.meanings.len() + usize::from(self.inline.is_some())
    }

    pub(super) fn uses_tree(&self, coordinate: &WorthQueryObservedSourceCoordinate) -> bool {
        match &self.inline {
            Some((key, _)) => key != coordinate,
            None => self.meanings.contains_key(coordinate),
        }
    }

    pub(super) fn coordinate_mut(
        &mut self,
        coordinate: &WorthQueryObservedSourceCoordinate,
    ) -> Option<&mut CoordinateMeanings> {
        if let Some((key, meanings)) = self.inline.as_mut()
            && key == coordinate
        {
            return Some(meanings);
        }
        self.meanings.get_mut(coordinate)
    }

    pub(super) fn insert_coordinate(
        &mut self,
        coordinate: WorthQueryObservedSourceCoordinate,
        meanings: CoordinateMeanings,
    ) {
        if self.inline.is_none() {
            self.inline = Some((coordinate, meanings));
        } else {
            self.meanings.insert(coordinate, meanings);
        }
    }

    pub(super) fn remove_coordinate(
        &mut self,
        coordinate: &WorthQueryObservedSourceCoordinate,
    ) -> Option<CoordinateMeanings> {
        if self
            .inline
            .as_ref()
            .is_some_and(|(key, _)| key == coordinate)
        {
            self.inline.take().map(|(_, meanings)| meanings)
        } else {
            self.meanings.remove(coordinate)
        }
    }
}
