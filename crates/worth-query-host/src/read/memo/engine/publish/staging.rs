use super::*;

impl Book {
    /// Gives up the place the earliest staged answer would be kept in. One
    /// that is to be saved still is.
    pub(super) fn keep_one_less(&mut self) -> bool {
        let kept = (self.staged.range_mut((Excluded(self.unkept), Unbounded)))
            .find(|(_, stage)| stage.record);
        let Some((&order, stage)) = kept else {
            return false;
        };
        self.unkept = order;
        stage.record = false;
        if let Some(charge) = &mut stage.charge {
            charge.give_up_entry();
        }
        if stage.save.is_none() {
            self.unstage(order);
        }
        true
    }

    /// Gives up the earliest staged answer.
    pub(super) fn stage_one_less(&mut self) -> bool {
        let earliest = self.staged.first_key_value().map(|(&order, _)| order);
        earliest.inspect(|&order| self.unstage(order)).is_some()
    }

    pub(super) fn unstage(&mut self, order: u64) {
        if let Some(stage) = self.staged.remove(&order)
            && self
                .done
                .get(&stage.identity)
                .is_some_and(Settled::recalled)
        {
            self.done.remove(&stage.identity);
        }
    }
}
