//! The explicit-stack evaluation machine.
//!
//! Frames, values, binders, and call activations live on heap stacks, so
//! evaluation depth never becomes native recursion. Each frame runs one
//! charged step: a step that cannot pay pushes its frame back, which leaves
//! the machine a complete, resumable value at every suspension point.

use std::sync::Arc;
use std::task::Poll;

use crate::error::{Detail, Error, ExpressionResult, Occurrence};
use crate::program::{Op, ProgramNode};
use crate::syntax::BinaryOp;

use crate::width::u32_to_usize;

use super::compile::{Compiled, Routine};
use super::comprehension::Iteration;
use super::invariant::Established;
use super::jobs::Job;
use super::meter::EvaluationMeter;
use super::paths::{ExpressionReadKind, Origin, Recorder};
use super::value::ExpressionValue;

/// A value and where it came from.
#[derive(Debug, Clone)]
pub(super) struct Held {
    pub(super) value: ExpressionValue,
    pub(super) origin: Origin,
}

impl Held {
    pub(super) fn computed(value: ExpressionValue) -> Self {
        Self {
            value,
            origin: Origin::Computed,
        }
    }
}

/// The meter and recorder every step charges.
#[derive(Debug)]
pub(super) struct Runtime {
    pub(super) meter: EvaluationMeter,
    pub(super) recorder: Recorder,
}

impl Runtime {
    /// Records that the whole of `held` was used.
    pub(super) fn consume(&mut self, held: &Held) -> ExpressionResult<()> {
        self.recorder
            .consume(&held.value, &held.origin, &mut self.meter)
    }

    /// Records a `kind` read of `held` when it is an operand path.
    pub(super) fn read(&mut self, held: &Held, kind: ExpressionReadKind) -> ExpressionResult<()> {
        self.recorder
            .read_origin(&held.origin, kind, &held.value, &mut self.meter)
    }
}

#[derive(Debug)]
pub(super) enum Frame {
    /// Visit a node.
    Eval(u32),
    /// Every child is evaluated; apply the node.
    Apply(u32),
    /// `&&`, `||`, or `??` after the left operand.
    Lazy(u32),
    /// A conditional after its condition.
    Choose(u32),
    /// A `let` after its value.
    Bind(u32),
    Unbind,
    /// A comprehension after its base, then between iterations.
    Loop(u32, Option<Box<Iteration>>),
    Job(u32, Box<Job>),
    Return,
}

impl Frame {
    fn node(&self) -> Option<u32> {
        match self {
            Self::Eval(node)
            | Self::Apply(node)
            | Self::Lazy(node)
            | Self::Choose(node)
            | Self::Bind(node)
            | Self::Loop(node, _)
            | Self::Job(node, _) => Some(*node),
            Self::Unbind | Self::Return => None,
        }
    }
}

/// One installed function call in progress.
#[derive(Debug)]
pub(super) struct Activation {
    pub(super) routine: usize,
    pub(super) arguments: Box<[Held]>,
    /// The calling node in the caller's routine.
    pub(super) site: u32,
}

/// What applying a node produced.
pub(super) enum Applied {
    Ready(Held),
    Job(Job),
    Call {
        routine: usize,
        arguments: Box<[Held]>,
    },
}

#[derive(Debug)]
pub(super) struct Machine {
    pub(super) compiled: Arc<Compiled>,
    pub(super) operands: Box<[Option<ExpressionValue>]>,
    pub(super) frames: Vec<Frame>,
    pub(super) values: Vec<Held>,
    pub(super) locals: Vec<Held>,
    pub(super) activations: Vec<Activation>,
    pub(super) runtime: Runtime,
}

impl Machine {
    pub(super) fn new(
        compiled: Arc<Compiled>,
        operands: Box<[Option<ExpressionValue>]>,
        meter: EvaluationMeter,
    ) -> ExpressionResult<Self> {
        let root = compiled.expression.root()?;
        Ok(Self {
            compiled,
            operands,
            frames: vec![Frame::Eval(root)],
            values: Vec::new(),
            locals: Vec::new(),
            activations: Vec::new(),
            runtime: Runtime {
                meter,
                recorder: Recorder::default(),
            },
        })
    }

    /// Runs one slice of at most `quantum` units: the result when evaluation
    /// completes, or `Pending` with the machine ready to resume.
    pub(super) fn run(&mut self, quantum: u64) -> Poll<ExpressionResult<ExpressionValue>> {
        self.runtime.meter.open_slice(quantum);
        while let Some(frame) = self.frames.pop() {
            let node = frame.node();
            match self.execute(frame) {
                Ok(step) if step.is_pending() => return Poll::Pending,
                Ok(_) => {}
                Err(denial) => {
                    let occurrence = node.and_then(|node| self.occurrence(node));
                    return Poll::Ready(Err(match occurrence {
                        Some(occurrence) => denial.with_occurrence(occurrence),
                        None => denial,
                    }));
                }
            }
        }
        Poll::Ready(self.finish())
    }

    fn finish(&mut self) -> ExpressionResult<ExpressionValue> {
        let result = self.pop()?;
        self.runtime.consume(&result)?;
        self.runtime.meter.output(result.value.logical_bytes())?;
        Ok(result.value)
    }

    /// Where a denial at `node` of the current routine occurred: inside an
    /// installed function, the outermost call site in the expression. A
    /// node outside the plan has no occurrence to report.
    fn occurrence(&self, node: u32) -> Option<Occurrence> {
        let node = self.activations.first().map_or(node, |call| call.site);
        let origin = self.compiled.expression.node(node).ok()?.origin;
        Some(
            origin
                .span()
                .map_or(Occurrence::Node(origin.syntax_node()), Occurrence::Source),
        )
    }

    /// The routine the innermost activation runs.
    pub(super) fn routine(&self) -> ExpressionResult<&Routine> {
        let index = self.activations.last().map_or(0, |call| call.routine);
        self.compiled.routine(index)
    }

    pub(super) fn node(&self, node: u32) -> ExpressionResult<&ProgramNode> {
        self.routine()?.node(node)
    }

    fn execute(&mut self, frame: Frame) -> ExpressionResult<Poll<()>> {
        match frame {
            Frame::Eval(node) => self.eval(node),
            Frame::Apply(node) => self.apply_node(node),
            Frame::Lazy(node) => self.lazy(node),
            Frame::Choose(node) => {
                let condition = self.pop()?;
                self.runtime.consume(&condition)?;
                let &[_, when_true, when_false] = &*self.node(node)?.children else {
                    return Err(Error::invariant("conditionals have three children"));
                };
                let branch = if condition.value.as_bool() == Some(true) {
                    when_true
                } else {
                    when_false
                };
                self.frames.push(Frame::Eval(branch));
                Ok(Poll::Ready(()))
            }
            Frame::Bind(node) => {
                let value = self.pop()?;
                self.locals.push(value);
                let &[_, body] = &*self.node(node)?.children else {
                    return Err(Error::invariant("let has a value and a body"));
                };
                self.frames.extend([Frame::Unbind, Frame::Eval(body)]);
                Ok(Poll::Ready(()))
            }
            Frame::Unbind => {
                self.locals.pop();
                Ok(Poll::Ready(()))
            }
            Frame::Loop(node, iteration) => self.iterate(node, iteration),
            Frame::Job(node, mut job) => match job.step(&mut self.runtime)? {
                Poll::Ready(held) => {
                    self.values.push(held);
                    Ok(Poll::Ready(()))
                }
                Poll::Pending => {
                    self.frames.push(Frame::Job(node, job));
                    Ok(Poll::Pending)
                }
            },
            Frame::Return => {
                self.activations.pop();
                Ok(Poll::Ready(()))
            }
        }
    }

    pub(super) fn pop(&mut self) -> ExpressionResult<Held> {
        self.values
            .pop()
            .established("evaluated operands precede their use")
    }

    fn eval(&mut self, node: u32) -> ExpressionResult<Poll<()>> {
        if self.runtime.meter.work(1)?.is_pending() {
            self.frames.push(Frame::Eval(node));
            return Ok(Poll::Pending);
        }
        let compiled = self.compiled.clone();
        let index = self.activations.last().map_or(0, |call| call.routine);
        let routine = compiled.routine(index)?;
        let program_node = routine.node(node)?;
        let children = &program_node.children;
        let first = || {
            children
                .first()
                .copied()
                .established("this node has a first child")
        };
        match &program_node.op {
            Op::Literal(_) => {
                let value = routine.literal(node)?.clone();
                self.values.push(Held::computed(value));
            }
            Op::Operand(slot) => {
                let held = self.operand(*slot)?;
                self.runtime.meter.read();
                self.values.push(held);
            }
            Op::Local(index) => {
                let held = self.locals.iter().rev().nth(u32_to_usize(*index));
                let held = held.cloned().established("locals bind every index")?;
                self.runtime.meter.read();
                self.values.push(held);
            }
            Op::Conditional => self
                .frames
                .extend([Frame::Choose(node), Frame::Eval(first()?)]),
            Op::Binary(BinaryOp::And | BinaryOp::Or | BinaryOp::Coalesce) => {
                self.frames
                    .extend([Frame::Lazy(node), Frame::Eval(first()?)]);
            }
            Op::Let => self
                .frames
                .extend([Frame::Bind(node), Frame::Eval(first()?)]),
            Op::Comprehension(_) => {
                self.frames
                    .extend([Frame::Loop(node, None), Frame::Eval(first()?)]);
            }
            Op::Field(_)
            | Op::Unary(_)
            | Op::Binary(_)
            | Op::Builtin(_)
            | Op::Call(_)
            | Op::List
            | Op::Map
            | Op::Record => {
                self.frames.push(Frame::Apply(node));
                self.frames
                    .extend(children.iter().rev().map(|child| Frame::Eval(*child)));
            }
        }
        Ok(Poll::Ready(()))
    }

    /// Operand `slot`: a root operand path, or a function argument.
    fn operand(&mut self, slot: u32) -> ExpressionResult<Held> {
        let position = u32_to_usize(slot);
        if let Some(call) = self.activations.last() {
            let argument = call.arguments.get(position);
            return argument.cloned().established("calls bind every parameter");
        }
        let bound = self.operands.get(position);
        let Some(value) = bound.established("operand slots index the inputs")?.clone() else {
            let (name, _) = self
                .compiled
                .slots
                .get(position)
                .established("operand slots index the plan's slots")?;
            return Err(Error::new(Detail::MissingOperand(name.to_string())));
        };
        let path = self
            .runtime
            .recorder
            .operand(slot, &mut self.runtime.meter)?;
        Ok(Held {
            value,
            origin: Origin::Path(path),
        })
    }

    fn apply_node(&mut self, node: u32) -> ExpressionResult<Poll<()>> {
        let extra = self.routine()?.cost(node)?;
        if extra > 0 && self.runtime.meter.work(extra)?.is_pending() {
            self.frames.push(Frame::Apply(node));
            return Ok(Poll::Pending);
        }
        let arity = self.node(node)?.children.len();
        let start = self.values.len().checked_sub(arity);
        let start = start.established("a node's children are evaluated before it")?;
        let arguments = self.values.split_off(start);
        match self.apply(node, arguments)? {
            Applied::Ready(held) => self.values.push(held),
            Applied::Job(job) => self.frames.push(Frame::Job(node, Box::new(job))),
            Applied::Call { routine, arguments } => {
                self.runtime.meter.call();
                let root = self.compiled.routine(routine)?.root()?;
                self.activations.push(Activation {
                    routine,
                    arguments,
                    site: node,
                });
                self.frames.extend([Frame::Return, Frame::Eval(root)]);
            }
        }
        Ok(Poll::Ready(()))
    }
}
