//! vscript — the visual-scripting graph compiler and virtual machine.
//!
//! A graph is a list of nodes with typed inputs. Compiling walks the graph from
//! its event entry, rejects cycles, and emits a flat instruction list with
//! patched jumps for `Branch`. Execution is a register machine with a hard step
//! budget, so a graph that loops forever stops with a diagnosable error instead
//! of hanging the editor.
//!
//! Simplified: numbers, booleans and short strings only; no arrays, structs,
//! function calls or coroutines. Two nodes of each kind are enough to run a
//! branching interaction, which is what the panels need first. Everything is
//! deterministic: variables live in a BTreeMap and instruction order comes from
//! node order.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Bool(bool),
    Text(String),
}

impl Value {
    pub fn num(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Value::Text(_) => 0.0,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Value::Num(n) => *n != 0.0,
            Value::Bool(b) => *b,
            Value::Text(t) => !t.is_empty(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Value::Num(_) => "number",
            Value::Bool(_) => "bool",
            Value::Text(_) => "text",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    /// Constant output.
    Literal(Value),
    /// Reads a script variable.
    GetVar(String),
    Add(usize, usize),
    Compare(usize, usize),
    /// `Branch(condition, then_index, else_index)`.
    Branch(usize, usize, usize),
    /// Runs `first` then `second`, returning `second`'s value.
    Sequence(usize, usize),
    SetVar(String, usize),
    /// Graph entry; a script may have exactly one.
    Event(String),
    /// Terminal node.
    Return(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: usize,
    pub kind: NodeKind,
    /// Editor position, ignored by the VM.
    pub at: [f32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub entry: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Instr {
    /// Write a constant into a node slot.
    Const(usize, Value),
    /// Write a script variable into a node slot.
    LoadVar(usize, String),
    /// Event entry writes 0 so `Return` on it is well defined.
    Event(usize),
    /// Copy one slot into another (branch/sequence results).
    Move(usize, usize),
    Add(usize, usize, usize),
    Compare(usize, usize, usize),
    SetVar(usize, String, usize),
    /// Jump when a slot is not truthy.
    JumpIfNot(usize, usize),
    Jump(usize),
    Return(usize),
    Halt,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CompileError {
    NoSuchNode(usize),
    NoEvent,
    MultipleEvents,
    Cycle(usize),
    MissingReturn,
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompileError::NoSuchNode(id) => write!(f, "node {id} does not exist"),
            CompileError::NoEvent => write!(f, "graph has no Event entry"),
            CompileError::MultipleEvents => write!(f, "graph has more than one Event entry"),
            CompileError::Cycle(id) => write!(f, "cycle through node {id}"),
            CompileError::MissingReturn => write!(f, "graph has no Return node"),
        }
    }
}

/// Dependency indices of a node, in evaluation order.
fn inputs(kind: &NodeKind) -> Vec<usize> {
    match kind {
        NodeKind::Literal(_) | NodeKind::GetVar(_) | NodeKind::Event(_) => vec![],
        NodeKind::Add(a, b) | NodeKind::Compare(a, b) | NodeKind::Sequence(a, b) => vec![*a, *b],
        NodeKind::Branch(c, a, b) => vec![*c, *a, *b],
        NodeKind::SetVar(_, v) => vec![*v],
        NodeKind::Return(v) => vec![*v],
    }
}

impl Graph {
    pub fn new(entry: usize) -> Graph {
        Graph { nodes: Vec::new(), entry }
    }

    pub fn add(&mut self, kind: NodeKind) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node { id, kind, at: [0.0, 0.0] });
        id
    }

    pub fn node(&self, id: usize) -> Result<&Node, CompileError> {
        self.nodes.get(id).ok_or(CompileError::NoSuchNode(id))
    }

    /// Cycle check over the whole graph, not just the entry's reachable set: an
    /// unreachable loop still means the graph will not compile, and naming it
    /// now is cheaper than debugging it later. Explicit stack, so a deep graph
    /// cannot overflow.
    pub fn check_acyclic(&self) -> Result<(), CompileError> {
        #[derive(Clone, Copy, PartialEq)]
        enum Mark {
            New,
            Open,
            Done,
        }
        if self.entry >= self.nodes.len() {
            return Err(CompileError::NoSuchNode(self.entry));
        }
        let mut marks = vec![Mark::New; self.nodes.len()];
        for root in 0..self.nodes.len() {
            if marks[root] != Mark::New {
                continue;
            }
            let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
            marks[root] = Mark::Open;
            while let Some((id, pos)) = stack.pop() {
                let deps = inputs(&self.node(id)?.kind);
                if pos < deps.len() {
                    stack.push((id, pos + 1));
                    let next = deps[pos];
                    if next >= self.nodes.len() {
                        return Err(CompileError::NoSuchNode(next));
                    }
                    match marks[next] {
                        Mark::Open => return Err(CompileError::Cycle(next)),
                        Mark::New => {
                            marks[next] = Mark::Open;
                            stack.push((next, 0));
                        }
                        Mark::Done => {}
                    }
                } else {
                    marks[id] = Mark::Done;
                }
            }
        }
        Ok(())
    }

    /// Compile to instructions. Every node owns one register slot, named by its
    /// id, so `Return`/`SetVar` can read the slot its input wrote. Emission is
    /// post-order from each `Return`, with `Event` nodes first, so control flow
    /// starts at the entry and every operand is written before it is read.
    pub fn compile(&self) -> Result<Vec<Instr>, CompileError> {
        let events = self
            .nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Event(_)))
            .count();
        if events == 0 {
            return Err(CompileError::NoEvent);
        }
        if events > 1 {
            return Err(CompileError::MultipleEvents);
        }
        if !self.nodes.iter().any(|n| matches!(n.kind, NodeKind::Return(_))) {
            return Err(CompileError::MissingReturn);
        }
        self.check_acyclic()?;

        let mut order: Vec<usize> = Vec::new();
        let mut seen = vec![false; self.nodes.len()];
        for (i, node) in self.nodes.iter().enumerate() {
            if matches!(node.kind, NodeKind::Event(_)) {
                self.visit(i, &mut order, &mut seen)?;
            }
        }
        for (i, node) in self.nodes.iter().enumerate() {
            if matches!(node.kind, NodeKind::Return(_)) {
                self.visit(i, &mut order, &mut seen)?;
            }
        }

        let mut out: Vec<Instr> = Vec::new();
        for id in order {
            match &self.node(id)?.kind {
                NodeKind::Literal(v) => out.push(Instr::Const(id, v.clone())),
                NodeKind::GetVar(name) => out.push(Instr::LoadVar(id, name.clone())),
                NodeKind::Event(_) => out.push(Instr::Event(id)),
                NodeKind::Add(a, b) => out.push(Instr::Add(id, *a, *b)),
                NodeKind::Compare(a, b) => out.push(Instr::Compare(id, *a, *b)),
                NodeKind::SetVar(name, v) => out.push(Instr::SetVar(id, name.clone(), *v)),
                NodeKind::Sequence(_, b) => out.push(Instr::Move(id, *b)),
                NodeKind::Branch(cond, then_id, else_id) => {
                    let patch = out.len();
                    out.push(Instr::JumpIfNot(*cond, 0));
                    out.push(Instr::Move(id, *then_id));
                    let jump = out.len();
                    out.push(Instr::Jump(0));
                    let else_pc = out.len();
                    out.push(Instr::Move(id, *else_id));
                    let end = out.len();
                    out[patch] = Instr::JumpIfNot(*cond, else_pc);
                    out[jump] = Instr::Jump(end);
                }
                NodeKind::Return(v) => out.push(Instr::Return(*v)),
            }
        }
        Ok(out)
    }

    /// Post-order DFS: dependencies are appended before the node that reads them.
    fn visit(&self, id: usize, order: &mut Vec<usize>, seen: &mut [bool]) -> Result<(), CompileError> {
        if seen[id] {
            return Ok(());
        }
        seen[id] = true;
        for dep in inputs(&self.node(id)?.kind) {
            self.visit(dep, order, seen)?;
        }
        order.push(id);
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Vm {
    pub vars: BTreeMap<String, Value>,
    pub steps: u64,
    pub budget: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunError {
    StepBudget,
    BadJump(usize),
    BadSlot(usize),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::StepBudget => write!(f, "script exceeded its step budget"),
            RunError::BadJump(t) => write!(f, "jump target {t} outside program"),
            RunError::BadSlot(s) => write!(f, "read uninitialised slot {s}"),
        }
    }
}

impl Vm {
    pub fn new(budget: u64) -> Vm {
        Vm { vars: BTreeMap::new(), steps: 0, budget: budget.max(1) }
    }

    /// Run a program. Variables persist between calls, which is what makes a
    /// script's state survive an interaction.
    pub fn run(&mut self, program: &[Instr]) -> Result<Value, RunError> {
        let mut slots: Vec<Option<Value>> = vec![None; program.len() + 64];
        let mut pc = 0usize;
        self.steps = 0;
        loop {
            self.steps += 1;
            if self.steps > self.budget {
                return Err(RunError::StepBudget);
            }
            let instr = program.get(pc).ok_or(RunError::BadJump(pc))?;
            match instr {
                Instr::Const(dst, v) => {
                    put(&mut slots, *dst, v.clone());
                    pc += 1;
                }
                Instr::LoadVar(dst, name) => {
                    let v = self.vars.get(name).cloned().unwrap_or(Value::Num(0.0));
                    put(&mut slots, *dst, v);
                    pc += 1;
                }
                Instr::Event(dst) => {
                    put(&mut slots, *dst, Value::Num(0.0));
                    pc += 1;
                }
                Instr::Move(dst, src) => {
                    let v = slot(&slots, *src)?;
                    put(&mut slots, *dst, v);
                    pc += 1;
                }
                Instr::Add(dst, a, b) => {
                    let x = slot(&slots, *a)?;
                    let y = slot(&slots, *b)?;
                    put(&mut slots, *dst, Value::Num(x.num() + y.num()));
                    pc += 1;
                }
                Instr::Compare(dst, a, b) => {
                    let x = slot(&slots, *a)?;
                    let y = slot(&slots, *b)?;
                    let equal = match (&x, &y) {
                        (Value::Text(p), Value::Text(q)) => p == q,
                        _ => (x.num() - y.num()).abs() < 1e-9,
                    };
                    put(&mut slots, *dst, Value::Bool(equal));
                    pc += 1;
                }
                Instr::SetVar(dst, name, src) => {
                    let value = slot(&slots, *src)?.clone();
                    self.vars.insert(name.clone(), value.clone());
                    // A `Return` may consume the SetVar, so it also owns a slot.
                    put(&mut slots, *dst, value);
                    pc += 1;
                }
                Instr::JumpIfNot(cond, target) => {
                    let c = slot(&slots, *cond)?;
                    if c.truthy() {
                        pc += 1;
                    } else {
                        pc = jump(*target, program)?;
                    }
                }
                Instr::Jump(target) => pc = jump(*target, program)?,
                Instr::Return(src) => return Ok(slot(&slots, *src)?.clone()),
                Instr::Halt => return Ok(Value::Num(0.0)),
            }
        }
    }
}

fn put(slots: &mut Vec<Option<Value>>, index: usize, value: Value) {
    if index >= slots.len() {
        slots.resize(index + 1, None);
    }
    slots[index] = Some(value);
}

fn slot(slots: &[Option<Value>], index: usize) -> Result<Value, RunError> {
    slots
        .get(index)
        .and_then(|s| s.clone())
        .ok_or(RunError::BadSlot(index))
}

fn jump(target: usize, program: &[Instr]) -> Result<usize, RunError> {
    if target > program.len() {
        return Err(RunError::BadJump(target));
    }
    Ok(target)
}

pub struct VScriptFeature;

impl Feature for VScriptFeature {
    fn key(&self) -> &'static str {
        "studio.p2.vscript"
    }
    fn name(&self) -> &'static str {
        "Visual scripting"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Graph::compile", "Graph::check_acyclic", "Vm::run"]
    }
    fn run(&self, c: &mut Checks) {
        // A graph that compares a variable against 3 and branches.
        //   event -> branch(x == 3, then=10, else=20)
        let mut g = Graph::new(0);
        let event = g.add(NodeKind::Event("interact".into()));
        let _ = event;
        let lit3 = g.add(NodeKind::Literal(Value::Num(3.0)));
        let get = g.add(NodeKind::GetVar("x".into()));
        let cmp = g.add(NodeKind::Compare(get, lit3));
        let then_val = g.add(NodeKind::Literal(Value::Num(10.0)));
        let else_val = g.add(NodeKind::Literal(Value::Num(20.0)));
        let branch = g.add(NodeKind::Branch(cmp, then_val, else_val));
        let _ret = g.add(NodeKind::Return(branch));

        let program = g.compile().expect("compiles");
        c.ok("program has instructions", program.len() >= 6);
        c.ok("program ends returns", matches!(program.last(), Some(Instr::Return(_))));

        let mut vm = Vm::new(1000);
        vm.vars.insert("x".into(), Value::Num(3.0));
        let taken = vm.run(&program).expect("runs");
        c.ok("then branch taken", taken == Value::Num(10.0));

        vm.vars.insert("x".into(), Value::Num(4.0));
        let other = vm.run(&program).expect("runs");
        c.ok("else branch taken", other == Value::Num(20.0));

        // Variables persist across runs and can be written.
        let mut state = Graph::new(0);
        state.add(NodeKind::Event("tick".into()));
        let get_visits = state.add(NodeKind::GetVar("visits".into()));
        let one = state.add(NodeKind::Literal(Value::Num(1.0)));
        let sum = state.add(NodeKind::Add(get_visits, one));
        let set = state.add(NodeKind::SetVar("visits".into(), sum));
        let ret2 = state.add(NodeKind::Return(set));
        let _ = ret2;
        let program2 = state.compile().expect("compiles");
        let mut counter = Vm::new(1000);
        counter.run(&program2).expect("first");
        counter.run(&program2).expect("second");
        c.ok("variable persists", counter.vars.get("visits") == Some(&Value::Num(2.0)));

        // A cycle is refused at compile time.
        let mut cyclic = Graph::new(0);
        cyclic.add(NodeKind::Event("e".into()));
        let a = cyclic.add(NodeKind::Literal(Value::Num(1.0)));
        let b = cyclic.add(NodeKind::Add(a, a));
        // Overwrite b's first input with itself: a self-cycle.
        cyclic.nodes[b].kind = NodeKind::Add(b, a);
        cyclic.add(NodeKind::Return(b));
        c.ok("cycle rejected", cyclic.compile().is_err());
        c.ok("cycle names the node", matches!(cyclic.check_acyclic(), Err(CompileError::Cycle(_))));

        // Missing event and missing return are diagnosed, not guessed.
        let mut no_event = Graph::new(0);
        no_event.add(NodeKind::Literal(Value::Num(1.0)));
        c.ok("no event rejected", no_event.compile() == Err(CompileError::NoEvent));
        let mut no_return = Graph::new(0);
        no_return.add(NodeKind::Event("e".into()));
        no_return.add(NodeKind::Literal(Value::Num(1.0)));
        c.ok("no return rejected", no_return.compile() == Err(CompileError::MissingReturn));

        // Two events is ambiguous.
        let mut two = Graph::new(0);
        two.add(NodeKind::Event("a".into()));
        two.add(NodeKind::Event("b".into()));
        two.add(NodeKind::Literal(Value::Num(1.0)));
        let r = two.add(NodeKind::Return(2));
        let _ = r;
        c.ok("multiple events rejected", two.compile() == Err(CompileError::MultipleEvents));

        // The step budget stops a runaway loop rather than hanging.
        // Program: 0 Jump(0), 1 Return(0)
        let looping = vec![Instr::Jump(0), Instr::Return(0)];
        let mut bounded = Vm::new(50);
        c.ok("budget stops loop", bounded.run(&looping) == Err(RunError::StepBudget));
        c.ok("budget counted", bounded.steps >= 50);

        // A wrong jump target is an error, not a panic.
        let bad = vec![Instr::Jump(99), Instr::Halt];
        let mut vm2 = Vm::new(10);
        c.ok("bad jump rejected", vm2.run(&bad) == Err(RunError::BadJump(99)));

        // Determinism: same input, same result.
        let mut d1 = Vm::new(1000);
        let mut d2 = Vm::new(1000);
        d1.vars.insert("x".into(), Value::Num(3.0));
        d2.vars.insert("x".into(), Value::Num(3.0));
        c.ok("deterministic", d1.run(&program) == d2.run(&program));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        VScriptFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn nested_branches_pick_the_inner_path() {
        // if (a == 1) { if (b == 2) { 100 } else { 200 } } else { 300 }
        let mut g = Graph::new(0);
        g.add(NodeKind::Event("e".into()));
        let one = g.add(NodeKind::Literal(Value::Num(1.0)));
        let two = g.add(NodeKind::Literal(Value::Num(2.0)));
        let ga = g.add(NodeKind::GetVar("a".into()));
        let gb = g.add(NodeKind::GetVar("b".into()));
        let ca = g.add(NodeKind::Compare(ga, one));
        let cb = g.add(NodeKind::Compare(gb, two));
        let v100 = g.add(NodeKind::Literal(Value::Num(100.0)));
        let v200 = g.add(NodeKind::Literal(Value::Num(200.0)));
        let inner = g.add(NodeKind::Branch(cb, v100, v200));
        let v300 = g.add(NodeKind::Literal(Value::Num(300.0)));
        let outer = g.add(NodeKind::Branch(ca, inner, v300));
        let r = g.add(NodeKind::Return(outer));
        let _ = r;
        let program = g.compile().expect("compiles");

        let mut vm = Vm::new(1000);
        vm.vars.insert("a".into(), Value::Num(1.0));
        vm.vars.insert("b".into(), Value::Num(2.0));
        assert_eq!(vm.run(&program), Ok(Value::Num(100.0)));
        vm.vars.insert("b".into(), Value::Num(9.0));
        assert_eq!(vm.run(&program), Ok(Value::Num(200.0)));
        vm.vars.insert("a".into(), Value::Num(0.0));
        assert_eq!(vm.run(&program), Ok(Value::Num(300.0)));
    }

    #[test]
    fn sequence_returns_its_second_input() {
        let mut g = Graph::new(0);
        g.add(NodeKind::Event("e".into()));
        let a = g.add(NodeKind::Literal(Value::Num(1.0)));
        let b = g.add(NodeKind::Literal(Value::Num(2.0)));
        let seq = g.add(NodeKind::Sequence(a, b));
        g.add(NodeKind::Return(seq));
        let program = g.compile().unwrap();
        let mut vm = Vm::new(100);
        assert_eq!(vm.run(&program), Ok(Value::Num(2.0)));
    }

    #[test]
    fn text_compare_is_exact() {
        let mut g = Graph::new(0);
        g.add(NodeKind::Event("e".into()));
        let a = g.add(NodeKind::Literal(Value::Text("open".into())));
        let b = g.add(NodeKind::Literal(Value::Text("open".into())));
        let c = g.add(NodeKind::Compare(a, b));
        g.add(NodeKind::Return(c));
        let program = g.compile().unwrap();
        let mut vm = Vm::new(100);
        assert_eq!(vm.run(&program), Ok(Value::Bool(true)));
    }
}
