//! Storage for exact Source coordinates, with inline room for one scalar result and its set.
use super::{
    material_storage::CoordinateMeanings, WorthQueryObservedSourceCoordinate,
    WorthQueryObservedSourceMeaningRegistryState,
};

impl WorthQueryObservedSourceMeaningRegistryState {
    pub(super) fn coordinate_count(&self) -> usize {
        self.meanings.len() + self.inline.iter().flatten().count()
    }

    pub(super) fn uses_tree(&self, coordinate: &WorthQueryObservedSourceCoordinate) -> bool {
        if self
            .inline
            .iter()
            .flatten()
            .any(|(key, _)| key == coordinate)
        {
            return false;
        }
        self.inline.iter().all(Option::is_some) || self.meanings.contains_key(coordinate)
    }

    pub(super) fn coordinate_mut(
        &mut self,
        coordinate: &WorthQueryObservedSourceCoordinate,
    ) -> Option<&mut CoordinateMeanings> {
        if let Some((_, meanings)) = self
            .inline
            .iter_mut()
            .flatten()
            .find(|(key, _)| key == coordinate)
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
        if let Some(slot) = self.inline.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some((coordinate, meanings));
        } else {
            self.meanings.insert(coordinate, meanings);
        }
    }

    pub(super) fn remove_coordinate(
        &mut self,
        coordinate: &WorthQueryObservedSourceCoordinate,
    ) -> Option<CoordinateMeanings> {
        if let Some(slot) = self
            .inline
            .iter_mut()
            .find(|slot| slot.as_ref().is_some_and(|(key, _)| key == coordinate))
        {
            slot.take().map(|(_, meanings)| meanings)
        } else {
            self.meanings.remove(coordinate)
        }
    }
}
