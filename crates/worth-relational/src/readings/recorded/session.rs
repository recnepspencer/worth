//! Streaming union. Once a category overflows, later observations of that
//! kind go directly to the coarse route, including across child boundaries.
use super::*;
#[derive(Default)]
pub struct ReadSession {
    reads: BTreeSet<RecordedRead>,
    units: usize,
    coarse: BTreeSet<Category>,
    recipes: BTreeSet<RecipeStamp>,
}
impl ReadSession {
    pub fn observe(&mut self, read: RecordedRead) {
        if self.units > 65536 {
            return;
        }
        if read.category().is_some_and(|c| self.coarse.contains(&c)) {
            let mut tables = BTreeMap::new();
            let mut reduced = BTreeSet::new();
            read.coarsen(&mut tables, &mut reduced);
            for (table, aspects) in tables {
                reduced.insert(RecordedRead::Table { table, aspects });
            }
            for item in reduced {
                self.insert(item);
            }
        } else {
            self.insert(read);
        }
        self.reduce();
    }
    fn insert(&mut self, read: RecordedRead) {
        let units = read.units();
        if self.reads.insert(read) {
            self.units += units;
        }
    }
    pub fn units(&self) -> usize {
        self.units
    }
    /// Whether areas have overflowed and the whole of `index` over `table`
    /// is already recorded, so another area of it would add nothing.
    pub fn covers_areas(&self, index: Name, table: TableId) -> bool {
        // An empty column set sorts first, so this finds any projection.
        let whole = RecordedRead::Index {
            index,
            table,
            projected: Aspects::new(),
        };
        self.coarse.contains(&Category::Areas)
            && matches!(
                self.reads.range(whole..).next(),
                Some(RecordedRead::Index { index: i, table: t, .. }) if (*i, *t) == (index, table)
            )
    }
    pub fn include(&mut self, reads: &RecordedReads) {
        self.recipes.extend(reads.recipes.iter().copied());
        self.coarse.extend(&reads.coarse);
        if !reads.coarse.is_empty() {
            let prior = std::mem::take(&mut self.reads);
            self.units = 0;
            for read in prior {
                self.observe(read);
            }
        }
        for read in &reads.reads {
            self.observe(read.clone());
        }
    }
    pub fn recipe(&mut self, recipe: RecipeStamp) {
        self.recipes.insert(recipe);
    }
    fn reduce(&mut self) {
        while self.units > 65536 {
            let mut sizes = BTreeMap::new();
            for read in &self.reads {
                if let Some(category) = read.category() {
                    *sizes.entry(category).or_insert(0usize) += read.units();
                }
            }
            let Some((largest, _)) = sizes.into_iter().max_by_key(|(_, n)| *n) else {
                break;
            };
            let mut tables = BTreeMap::new();
            let mut reduced = BTreeSet::new();
            self.coarse.insert(largest);
            for read in std::mem::take(&mut self.reads) {
                if read.category() != Some(largest) {
                    reduced.insert(read);
                    continue;
                }
                read.coarsen(&mut tables, &mut reduced);
            }
            for (table, aspects) in tables {
                reduced.insert(RecordedRead::Table { table, aspects });
            }
            self.reads = reduced;
            self.units = self.reads.iter().map(RecordedRead::units).sum();
        }
    }
    pub fn finish(self) -> RecordedReads {
        RecordedReads {
            reads: self.reads.into_iter().collect(),
            recipes: self.recipes,
            units: self.units,
            coarse: self.coarse,
        }
    }
}
