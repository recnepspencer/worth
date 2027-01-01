//! Streaming union. Once a category overflows, later observations of that
//! kind go directly to the coarse route, including across child boundaries.
use super::*;

#[derive(Default)]
pub struct ReadSession {
    reads: BTreeSet<RecordedRead>,
    asked: Vec<RecordedRead>,
    rows: BTreeMap<EntityId, FieldSelection>,
    tables: BTreeMap<TableId, (FieldSelection, Aspects)>,
    indexes: BTreeMap<(Name, TableId), FieldSelection>,
    units: usize,
    coarse: BTreeSet<Category>,
    recipes: BTreeSet<RecipeStamp>,
}

fn merge<K: Ord>(
    map: &mut BTreeMap<K, FieldSelection>,
    key: K,
    selection: FieldSelection,
    units: &mut usize,
) {
    let held = map.entry(key).or_insert_with(|| {
        *units += 1;
        FieldSelection::Fields(Aspects::new())
    });
    *units -= selection_units(held, 0);
    held.union(selection);
    *units += selection_units(held, 0);
}

impl ReadSession {
    pub fn observe(&mut self, read: RecordedRead) {
        if self.units > crate::MAX_READING_UNITS {
            return;
        }
        if read.category().is_some_and(|c| self.coarse.contains(&c)) {
            read.coarsen(|item| self.insert(item));
        } else {
            self.insert(read);
        }
        self.reduce();
    }

    fn insert(&mut self, read: RecordedRead) {
        match read {
            RecordedRead::Asked { recipe, .. } => {
                self.recipes.insert(recipe);
                self.units += read.units();
                self.asked.push(read);
            }
            RecordedRead::Row { row, aspects } => {
                merge(&mut self.rows, row, aspects, &mut self.units)
            }
            RecordedRead::Index {
                index,
                table,
                projected,
            } => merge(
                &mut self.indexes,
                (index, table),
                projected,
                &mut self.units,
            ),
            RecordedRead::Table {
                table,
                aspects,
                outputs,
            } => {
                let (held, prior) = self.tables.entry(table).or_insert_with(|| {
                    self.units += 1;
                    (FieldSelection::Fields(Aspects::new()), Aspects::new())
                });
                self.units -= selection_units(held, prior.len());
                held.union(aspects);
                prior.extend(outputs);
                self.units += selection_units(held, prior.len());
            }
            RecordedRead::Witness { .. }
            | RecordedRead::Group { .. }
            | RecordedRead::Resolution(..)
            | RecordedRead::HeldName(_)
            | RecordedRead::Lineage(..)
            | RecordedRead::Neighbours { .. }
            | RecordedRead::NeighbourBatch { .. }
            | RecordedRead::Output { .. }
            | RecordedRead::Area { .. }
            | RecordedRead::Query { .. }
            | RecordedRead::Coverage { .. }
            | RecordedRead::Relation { .. }
            | RecordedRead::Pairs { .. } => {
                let units = read.units();
                if self.reads.insert(read) {
                    self.units += units;
                }
            }
        }
    }

    pub fn units(&self) -> usize {
        self.units
    }
    /// A coarsened spatial selection covers only the columns recorded.
    pub fn covers_areas(&self, index: Name, table: TableId, projected: &FieldSelection) -> bool {
        self.coarse.contains(&Category::Areas)
            && self
                .indexes
                .get(&(index, table))
                .is_some_and(|held| match (held, projected) {
                    (FieldSelection::Whole, _) => true,
                    (FieldSelection::Fields(_), FieldSelection::Whole) => false,
                    (FieldSelection::Fields(have), FieldSelection::Fields(asked)) => {
                        asked.is_subset(have)
                    }
                })
    }

    pub fn include(&mut self, reads: &RecordedReads) {
        self.recipes.extend(reads.recipes.iter().copied());
        for &category in &reads.coarse {
            if !self.coarse.contains(&category) {
                self.widen(category, true);
            }
        }
        for read in &reads.reads {
            self.observe(read.clone());
        }
    }
    pub(crate) fn has_recipe(&self, recipe: &RecipeStamp) -> bool {
        self.recipes.contains(recipe)
    }

    pub fn recipe(&mut self, recipe: RecipeStamp) {
        self.recipes.insert(recipe);
    }

    // Trial the coarse routes against the columns already retained. A
    // single batch can cost *more* as a relation plus a table. Leave it
    // exact unless a child already committed to that wider category.
    fn widen(&mut self, category: Category, inherited: bool) -> bool {
        let mut wider = Self {
            units: self.units,
            tables: self.tables.clone(),
            indexes: self.indexes.clone(),
            ..Self::default()
        };
        let mut replace = |read: RecordedRead| {
            wider.units -= read.units();
            read.coarsen(|coarse| {
                if !self.reads.contains(&coarse) {
                    wider.insert(coarse);
                }
            });
        };
        if category == Category::Rows {
            for (&row, aspects) in &self.rows {
                replace(RecordedRead::Row {
                    row,
                    aspects: aspects.clone(),
                });
            }
        } else {
            for read in self.reads.iter().filter(|r| r.category() == Some(category)) {
                replace(read.clone());
            }
        }
        if !inherited && wider.units >= self.units {
            return false;
        }
        if category == Category::Rows {
            self.rows.clear();
        } else {
            self.reads.retain(|r| r.category() != Some(category));
        }
        self.reads.append(&mut wider.reads);
        self.tables = wider.tables;
        self.indexes = wider.indexes;
        self.units = wider.units;
        self.coarse.insert(category);
        true
    }

    fn reduce(&mut self) {
        while self.units > crate::MAX_READING_UNITS {
            let mut sizes = BTreeMap::new();
            if !self.rows.is_empty() {
                sizes.insert(
                    Category::Rows,
                    self.rows
                        .values()
                        .map(|fields| selection_units(fields, 0))
                        .sum::<usize>(),
                );
            }
            for read in &self.reads {
                if let Some(category) = read.category() {
                    *sizes.entry(category).or_default() += read.units();
                }
            }
            let mut categories: Vec<_> = sizes.into_iter().collect();
            categories.sort_by_key(|&(_, size)| size);
            if !categories
                .into_iter()
                .rev()
                .any(|(category, _)| self.widen(category, false))
            {
                break;
            }
        }
    }

    pub fn finish(mut self) -> RecordedReads {
        self.reads.extend(
            self.rows
                .into_iter()
                .map(|(row, aspects)| RecordedRead::Row { row, aspects }),
        );
        self.reads
            .extend(self.tables.into_iter().map(|(table, (aspects, outputs))| {
                RecordedRead::Table {
                    table,
                    aspects,
                    outputs,
                }
            }));
        self.reads
            .extend(self.indexes.into_iter().map(|((index, table), projected)| {
                RecordedRead::Index {
                    index,
                    table,
                    projected,
                }
            }));
        RecordedReads {
            reads: self.reads.into_iter().chain(self.asked).collect(),
            recipes: self.recipes,
            units: self.units,
            coarse: self.coarse,
        }
    }
}
