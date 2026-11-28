//! Mutable page custody exists only within one actual predecessor writer.
use super::*;
use std::rc::Rc;
use worth_execution::ExecutionOrderedMap;
mod seal;

/// Read-only observation of directory cells installed by one consuming seal.
#[derive(Clone)]
pub struct PageSealObservation(Rc<Cell<usize>>);

impl PageSealObservation {
    pub fn allocated_branches(&self) -> usize {
        self.0.get()
    }
}

pub struct PageEdit<'a, Node> {
    base: NodePages<Node>,
    execution: ExecutionRequest<'a, 'a>,
    touched: ExecutionOrderedMap<usize, Rc<WorkingPage<'a, Node>>>,
    sealed_branches: Rc<Cell<usize>>,
}
struct WorkingPage<'a, Node> {
    open: RefCell<OpenPage<'a, Node>>,
    _memory: Option<ExecutionMemoryReservation>,
}
struct OpenPage<'a, Node> {
    builder: Option<ExecutionRequestArrayBuilder<'a, 'a, Option<Node>>>,
    occupied: usize,
}
impl<'a, Node: Clone> PageEdit<'a, Node> {
    pub fn new(base: NodePages<Node>, execution: ExecutionRequest<'a, 'a>) -> Self {
        Self {
            base,
            execution,
            touched: ExecutionOrderedMap::default(),
            sealed_branches: Rc::new(Cell::new(0)),
        }
    }
    #[doc(hidden)]
    pub fn observe_seal(&self) -> PageSealObservation {
        PageSealObservation(Rc::clone(&self.sealed_branches))
    }

    pub fn execution(&self) -> ExecutionRequest<'a, 'a> {
        self.execution
    }
    pub fn get<M: NodePageControl>(
        &self,
        ordinal: usize,
        control: &M,
    ) -> Result<Option<NodeRead<'_, Node>>, M::Error> {
        quote_lookup(control, self.touched.len(), size_of::<usize>())?;
        if let Some(page) = self.touched.get(&(ordinal >> PAGE_BITS)) {
            return Ok(Ref::filter_map(page.open.borrow(), |open| {
                open.builder
                    .as_ref()
                    .expect("only consuming seal takes a page")
                    .elements()[ordinal & (PAGE_SIZE - 1)]
                    .as_ref()
            })
            .ok()
            .map(NodeRead::Scratch));
        }
        self.base
            .get(ordinal, control)
            .map(|node| node.map(NodeRead::Retained))
    }
    pub fn replace<M: NodePageControl>(
        &mut self,
        ordinal: usize,
        value: Option<Node>,
        control: &M,
    ) -> Result<(), M::Error> {
        let key = ordinal >> PAGE_BITS;
        quote_lookup(control, self.touched.len(), size_of::<usize>())?;
        let page = match self.touched.get(&key) {
            Some(page) => Rc::clone(page),
            None => {
                let page = self.copy_page(key, control)?;
                for _ in 0..4 {
                    quote_lookup(control, self.touched.len(), size_of::<usize>() * 18)?;
                }
                self.touched
                    .insert_cloned_native_for_request(&key, &page, self.execution)
                    .map_err(|cause| control.refuse(NodePageDenial::Ordered(cause)))?;
                page
            }
        };
        let mut open = page.open.borrow_mut();
        let builder = open.builder.as_mut().expect("writer has not sealed");
        let index = ordinal & (PAGE_SIZE - 1);
        let before = builder.elements()[index].is_some();
        let after = value.is_some();
        builder
            .replace_initialized(index, value)
            .map_err(|cause| control.refuse(NodePageDenial::Storage(cause)))?;
        match (before, after) {
            (false, true) => open.occupied += 1,
            (true, false) => open.occupied -= 1,
            _ => {}
        }
        drop(open);
        control.poll()
    }
    fn copy_page<M: NodePageControl>(
        &self,
        key: usize,
        control: &M,
    ) -> Result<Rc<WorkingPage<'a, Node>>, M::Error> {
        let original = self.base.page_values(key, control)?;
        let mut builder = ExecutionRequestArrayBuilder::allocate(self.execution, PAGE_SIZE)
            .map_err(|cause| control.refuse(NodePageDenial::Storage(cause)))?;
        let mut occupied = 0;
        for index in 0..PAGE_SIZE {
            control.checkpoint(1)?;
            let value = original.and_then(|page| page[index].clone());
            occupied += usize::from(value.is_some());
            builder
                .push(value)
                .map_err(|cause| control.refuse(NodePageDenial::Storage(cause)))?;
        }
        let memory = header_memory::<WorkingPage<'a, Node>, _>(&self.execution, control)?;
        Ok(Rc::new(WorkingPage {
            open: RefCell::new(OpenPage {
                builder: Some(builder),
                occupied,
            }),
            _memory: memory,
        }))
    }
    pub fn seal<M: NodePageControl>(self, control: &M) -> Result<NodePages<Node>, M::Error> {
        control.poll()?;
        if self.touched.is_empty() {
            return Ok(self.base);
        }
        let mut ordered =
            ExecutionRequestArrayBuilder::allocate(self.execution, self.touched.len())
                .map_err(|cause| control.refuse(NodePageDenial::Storage(cause)))?;
        for (key, page) in self.touched.iter() {
            control.checkpoint(1)?;
            ordered
                .push((*key, page.as_ref()))
                .map_err(|cause| control.refuse(NodePageDenial::Storage(cause)))?;
        }
        let ordered = ordered
            .seal()
            .map_err(|cause| control.refuse(NodePageDenial::Storage(cause)))?;
        let root = seal::Batch {
            pages: ordered.elements(),
            execution: self.execution,
            control,
            allocations: &self.sealed_branches,
        }
        .subtree(self.base.root, 0..self.touched.len())?;
        control.poll()?;
        Ok(NodePages { root })
    }
}

fn quote_lookup<M: NodePageControl>(
    control: &M,
    count: usize,
    key_bytes: usize,
) -> Result<(), M::Error> {
    let count = count
        .checked_add(1)
        .ok_or_else(|| control.refuse(NodePageDenial::CapacityOverflow))?;
    let height = u64::from(usize::BITS - count.leading_zeros());
    control.checkpoint((height * 2 + 1) * (key_bytes as u64 + 1))
}
