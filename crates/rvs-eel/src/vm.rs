//! One EEL VM per effect instance, as in vis_avs (`avs_eelif.cpp`): its
//! variables are shared by all of the effect's code blocks, its `megabuf`
//! is private, and `reg00..99` / `gmegabuf` / `rand()` come from
//! [`Globals`].
//!
//! ```text
//!  let mut vm = Vm::new();
//!  let x = vm.var("x");                    effect inputs/outputs by slot
//!  let point = vm.compile(b"x = sin(i)");  names resolved once
//!  vm.set(i, 0.5); vm.run(&point, &mut globals, &mut host); vm.get(x)
//! ```

use std::collections::HashMap;

use rvs_core::frame::Globals;
use rvs_core::memory::{MEGABUF_BLOCKS, PagedMemory};
use rvs_core::types::EelNum;

use crate::Host;
use crate::Program;
use crate::interp::{self, Exec, Node};

/// A variable slot in one [`Vm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VarId(u32);

/// A compiled code block, bound to the [`Vm`] that compiled it.
#[derive(Debug, Clone)]
pub struct Code {
    /// Statements with diagnostics (dropped ones and why).
    pub program: Program,
    nodes: Vec<Node>,
    vm: u64,
}

impl Code {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct Vm {
    names: HashMap<Box<str>, u32>,
    vars: Vec<EelNum>,
    megabuf: PagedMemory,
    stack: Vec<EelNum>,
    id: u64,
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

impl Vm {
    pub fn new() -> Self {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Vm {
            names: HashMap::new(),
            vars: Vec::new(),
            megabuf: PagedMemory::new(MEGABUF_BLOCKS),
            stack: Vec::new(),
            id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// The slot for `name` (case-insensitive), created on first use.
    pub fn var(&mut self, name: &str) -> VarId {
        VarId(self.slot(&name.to_ascii_lowercase()))
    }

    fn slot(&mut self, lower: &str) -> u32 {
        if let Some(&i) = self.names.get(lower) {
            return i;
        }
        let i = u32::try_from(self.vars.len()).unwrap_or(u32::MAX);
        self.names.insert(lower.into(), i);
        self.vars.push(0.0);
        i
    }

    pub fn get(&self, v: VarId) -> EelNum {
        self.vars[v.0 as usize]
    }

    pub fn set(&mut self, v: VarId, value: EelNum) {
        self.vars[v.0 as usize] = value;
    }

    /// Compile a code block for this VM.
    pub fn compile(&mut self, src: &[u8]) -> Code {
        let program = Program::compile(src);
        let nodes = program
            .statements()
            .map(|e| interp::lower(e, &mut |name| self.slot(name)))
            .collect();
        Code {
            program,
            nodes,
            vm: self.id,
        }
    }

    /// Run a block. Code compiled by another VM does nothing (its slots
    /// would point at the wrong variables).
    pub fn run(&mut self, code: &Code, globals: &mut Globals, host: &mut dyn Host) {
        if code.vm != self.id {
            return;
        }
        let mut exec = Exec {
            vars: &mut self.vars,
            megabuf: &mut self.megabuf,
            stack: &mut self.stack,
            globals,
            host,
        };
        for n in &code.nodes {
            exec.eval(n);
        }
    }

    /// Zero all variables (`AVS_EEL_IF_resetvars`); `megabuf` is kept.
    pub fn reset_vars(&mut self) {
        self.vars.iter_mut().for_each(|v| *v = 0.0);
    }

    /// All variables with their current values (names lower-case).
    pub fn variables(&self) -> impl Iterator<Item = (&str, EelNum)> {
        self.names
            .iter()
            .map(|(n, &i)| (&**n, self.vars[i as usize]))
    }

    /// The effect's private memory.
    pub fn megabuf(&self) -> &PagedMemory {
        &self.megabuf
    }
}
