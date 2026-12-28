//! Call frame metadata for active function and closure invocations.
//! Core stack-based virtual machine for executing Koma bytecode chunks.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::bytecode::{Chunk, Opcode};
use crate::memory::{GcRef, GcHeap};
use crate::runtime::{
    ClosureObj, ConstValue, EnumObj, FunctionObj, HeapObject,
    InstanceObj, ModuleObj, StructObj, Type, UpvalueObj, Value, VariantObj,
};

/// Single active call frame on the VM call stack.
#[derive(Debug, Clone)]
pub struct CallFrame {
    /// Heap reference to the called [`crate::runtime::value::FunctionObj`] or [`crate::runtime::value::ClosureObj`].
    pub callee_ref: GcRef,
    /// Heap reference to the [`crate::runtime::value::FunctionObj`] providing bytecode.
    pub function_ref: GcRef,
    /// Current instruction pointer inside `function_ref`'s chunk.
    pub ip: usize,
    /// Base slot index inside the VM's local variable table.
    pub base_slot: usize,
}

/// Explicit runtime errors raised during VM execution.
#[derive(Debug, Clone, PartialEq)]
pub enum VmError {
    /// Operand stack underflow.
    StackUnderflow,
    /// Invalid or out-of-bounds instruction pointer.
    InvalidIp,
    /// Invalid or truncated operand in bytecode.
    InvalidOperand,
    /// Unknown opcode byte.
    UnknownOpcode(u8),
    /// Invalid constant pool index.
    InvalidConstant(u16),
    /// Operand type does not match instruction expectations.
    TypeMismatch(&'static str),
    /// Value cannot be invoked with `Call`.
    NotCallable,
    /// Argument count passed to `Call` does not match function arity.
    ArityMismatch { expected: usize, got: usize },
    /// Division or remainder by zero.
    DivisionByZero,
    /// Shift count outside `0..64`.
    InvalidShift(i64),
    /// Referenced local slot is out of bounds.
    InvalidLocal(usize),
    /// Referenced upvalue index is out of bounds for the active closure.
    InvalidUpvalue(usize),
    /// Referenced global/module binding was not found.
    MissingBinding(String),
    /// Referenced field, variant tag, or schema key is missing or duplicated.
    MissingField(String),
    /// Jump target offset is out of bounds.
    InvalidJump(usize),
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StackUnderflow => write!(f, "operand stack underflow"),
            Self::InvalidIp => write!(f, "invalid instruction pointer"),
            Self::InvalidOperand => write!(f, "invalid or truncated bytecode operand"),
            Self::UnknownOpcode(b) => write!(f, "unknown opcode 0x{b:02X}"),
            Self::InvalidConstant(idx) => write!(f, "invalid constant index {idx}"),
            Self::TypeMismatch(msg) => write!(f, "type mismatch: {msg}"),
            Self::NotCallable => write!(f, "value is not callable"),
            Self::ArityMismatch { expected, got } => {
                write!(f, "arity mismatch: expected {expected} arguments, got {got}")
            }
            Self::DivisionByZero => write!(f, "division by zero"),
            Self::InvalidShift(n) => write!(f, "invalid shift count {n} (must be in 0..64)"),
            Self::InvalidLocal(slot) => write!(f, "invalid local slot {slot}"),
            Self::InvalidUpvalue(idx) => write!(f, "invalid upvalue index {idx}"),
            Self::MissingBinding(name) => write!(f, "missing binding `{name}`"),
            Self::MissingField(name) => write!(f, "missing or invalid field `{name}`"),
            Self::InvalidJump(target) => write!(f, "invalid jump target {target}"),
        }
    }
}

impl std::error::Error for VmError {}

/// Koma stack-based virtual machine.
pub struct KomaVm {
    /// Garbage-collected object heap.
    pub heap: GcHeap,
    /// Operand evaluation stack.
    pub stack: Vec<Value>,
    /// Flat local variable storage across call frames.
    pub locals: Vec<Value>,
    /// Top-level / module bindings (`:=`).
    pub globals: BTreeMap<String, Value>,
    /// Active call frames.
    pub frames: Vec<CallFrame>,
}

impl Default for KomaVm {
    fn default() -> Self {
        Self::new()
    }
}

impl KomaVm {
    /// Creates a new [`KomaVm`] with an empty heap, stack, locals, globals, and call stack.
    pub fn new() -> Self {
        Self {
            heap: GcHeap::default(),
            stack: Vec::new(),
            locals: Vec::new(),
            globals: BTreeMap::new(),
            frames: Vec::new(),
        }
    }

    /// Infers the [`Type`] of a runtime [`Value`].
    pub fn infer_type(&self, val: Value) -> Result<Type, VmError> {
        match val {
            Value::Int(_) => Ok(Type::Int),
            Value::Uint(_) => Ok(Type::Uint),
            Value::Float(_) => Ok(Type::Float),
            Value::Bool(_) => Ok(Type::Bool),
            Value::Unit => Ok(Type::Unit),
            Value::Obj(r) => match self.heap.get(r) {
                Some(HeapObject::Str(_)) => Ok(Type::Str),
                Some(HeapObject::Function(f)) => Ok(Type::Callable(f.function.signature.clone())),
                Some(HeapObject::Closure(c)) => match self.heap.get(c.function_ref) {
                    Some(HeapObject::Function(f)) => {
                        Ok(Type::Callable(f.function.signature.clone()))
                    }
                    _ => Err(VmError::TypeMismatch("closure targets non-function")),
                },
                Some(HeapObject::Upvalue(uv)) => self.infer_type(uv.value),
                Some(HeapObject::Struct(_)) => Ok(Type::Type),
                Some(HeapObject::Enum(_)) => Ok(Type::Type),
                Some(HeapObject::Instance(inst)) => match self.heap.get(inst.struct_ref) {
                    Some(HeapObject::Struct(s)) => {
                        let mut fields = BTreeMap::new();
                        for (k, &v) in &inst.fields {
                            fields.insert(k.clone(), self.infer_type(v)?);
                        }
                        if fields.is_empty() && !s.fields.is_empty() {
                            return Ok(Type::Type);
                        }
                        Ok(Type::Struct(crate::runtime::StructType { fields }))
                    }
                    _ => Err(VmError::TypeMismatch("instance schema is not a Struct")),
                },
                Some(HeapObject::Variant(vr)) => match self.heap.get(vr.enum_type_ref) {
                    Some(HeapObject::Enum(e)) => {
                        let mut variants = BTreeMap::new();
                        let mut payload_fields = BTreeMap::new();
                        for (k, &v) in &vr.payload {
                            payload_fields.insert(k.clone(), self.infer_type(v)?);
                        }
                        for tag in e.variants.keys() {
                            if tag == &vr.tag {
                                variants.insert(
                                    tag.clone(),
                                    crate::runtime::StructType {
                                        fields: payload_fields.clone(),
                                    },
                                );
                            } else {
                                variants.insert(
                                    tag.clone(),
                                    crate::runtime::StructType {
                                        fields: BTreeMap::new(),
                                    },
                                );
                            }
                        }
                        Ok(Type::Enum(crate::runtime::EnumType { variants }))
                    }
                    _ => Err(VmError::TypeMismatch("variant schema is not an Enum")),
                },
                Some(HeapObject::Module(_)) => Ok(Type::Module),
                Some(HeapObject::Type(_)) => Ok(Type::Type),
                None => Err(VmError::TypeMismatch("dangling heap reference")),
            },
        }
    }

    /// Executes a top-level [`Chunk`] and returns the resulting [`Value`].
    pub fn execute_chunk(&mut self, chunk: Chunk) -> Result<Value, VmError> {
        let fn_ref = self.heap.alloc(HeapObject::Function(FunctionObj {
            function: crate::runtime::Function {
                signature: crate::runtime::CallableType {
                    param_types: Vec::new(),
                    return_type: Box::new(Type::Unit),
                },
                chunk,
            },
        }));
        let base_slot = self.locals.len();
        self.frames.push(CallFrame {
            callee_ref: fn_ref,
            function_ref: fn_ref,
            ip: 0,
            base_slot,
        });

        self.run_loop()
    }

    fn current_chunk(&self) -> Result<&Chunk, VmError> {
        let frame = self.frames.last().ok_or(VmError::InvalidIp)?;
        match self.heap.get(frame.function_ref) {
            Some(HeapObject::Function(f)) => Ok(&f.function.chunk),
            _ => Err(VmError::InvalidIp),
        }
    }

    fn read_u8_op(&mut self) -> Result<u8, VmError> {
        let frame_idx = self.frames.len().checked_sub(1).ok_or(VmError::InvalidIp)?;
        let ip = self.frames[frame_idx].ip;
        let byte = {
            let chunk = self.current_chunk()?;
            *chunk.code.get(ip).ok_or(VmError::InvalidIp)?
        };
        self.frames[frame_idx].ip = ip + 1;
        Ok(byte)
    }

    fn read_u16_op(&mut self) -> Result<u16, VmError> {
        let frame_idx = self.frames.len().checked_sub(1).ok_or(VmError::InvalidIp)?;
        let ip = self.frames[frame_idx].ip;
        let val = {
            let chunk = self.current_chunk()?;
            chunk.read_u16(ip).ok_or(VmError::InvalidOperand)?
        };
        self.frames[frame_idx].ip = ip + 2;
        Ok(val)
    }

    fn pop(&mut self) -> Result<Value, VmError> {
        self.stack.pop().ok_or(VmError::StackUnderflow)
    }

    fn peek(&self) -> Result<Value, VmError> {
        self.stack.last().copied().ok_or(VmError::StackUnderflow)
    }

    fn materialize_constant(&mut self, c: &ConstValue) -> Result<Value, VmError> {
        match c {
            ConstValue::Int(i) => Ok(Value::Int(*i)),
            ConstValue::Uint(u) => Ok(Value::Uint(*u)),
            ConstValue::Float(f) => Ok(Value::Float(*f)),
            ConstValue::Bool(b) => Ok(Value::Bool(*b)),
            ConstValue::Str(s) => {
                let r = self.heap.alloc(HeapObject::Str(s.clone()));
                Ok(Value::Obj(r))
            }
            ConstValue::Unit => Ok(Value::Unit),
            ConstValue::Function(func) => {
                let r = self.heap.alloc(HeapObject::Function(FunctionObj {
                    function: func.clone(),
                }));
                Ok(Value::Obj(r))
            }
            ConstValue::Module(m) => {
                let mut members = BTreeMap::new();
                for (name, val) in &m.members {
                    let materialized = self.materialize_constant(val)?;
                    members.insert(name.clone(), materialized);
                }
                let r = self.heap.alloc(HeapObject::Module(ModuleObj { members }));
                Ok(Value::Obj(r))
            }
            ConstValue::Type(ty) => {
                let r = self.heap.alloc(HeapObject::Type(ty.clone()));
                Ok(Value::Obj(r))
            }
        }
    }

    fn expect_str(&self, val: Value) -> Result<String, VmError> {
        let r = val
            .as_gc_ref()
            .ok_or(VmError::TypeMismatch("expected Str heap object"))?;
        match self.heap.get(r) {
            Some(HeapObject::Str(s)) => Ok(s.clone()),
            _ => Err(VmError::TypeMismatch("expected Str heap object")),
        }
    }

    fn run_loop(&mut self) -> Result<Value, VmError> {
        while !self.frames.is_empty() {
            let raw_op = self.read_u8_op()?;
            let op = Opcode::from_u8(raw_op).ok_or(VmError::UnknownOpcode(raw_op))?;

            match op {
                Opcode::Const => {
                    let idx = self.read_u16_op()?;
                    let c = {
                        let chunk = self.current_chunk()?;
                        chunk
                            .constants
                            .get(idx as usize)
                            .cloned()
                            .ok_or(VmError::InvalidConstant(idx))?
                    };
                    let val = self.materialize_constant(&c)?;
                    self.stack.push(val);
                }
                Opcode::Pop => {
                    let _ = self.pop()?;
                }
                Opcode::Dup => {
                    let top = self.peek()?;
                    self.stack.push(top);
                }

                Opcode::StoreLocal => {
                    let slot = self.read_u16_op()? as usize;
                    let val = self.pop()?;
                    let base = self.frames.last().ok_or(VmError::InvalidIp)?.base_slot;
                    let idx = base + slot;
                    if self.locals.len() <= idx {
                        self.locals.resize(idx + 1, Value::Unit);
                    }
                    self.locals[idx] = val;
                    self.stack.push(Value::Unit);
                }
                Opcode::LoadLocal => {
                    let slot = self.read_u16_op()? as usize;
                    let base = self.frames.last().ok_or(VmError::InvalidIp)?.base_slot;
                    let idx = base + slot;
                    let val = self.locals.get(idx).copied().unwrap_or(Value::Unit);
                    self.stack.push(val);
                }
                Opcode::StoreGlobal => {
                    let name_idx = self.read_u16_op()?;
                    let val = self.pop()?;
                    let name = self.const_string(name_idx)?;
                    self.globals.insert(name, val);
                    self.stack.push(Value::Unit);
                }
                Opcode::LoadGlobal => {
                    let name_idx = self.read_u16_op()?;
                    let name = self.const_string(name_idx)?;
                    let val = self
                        .globals
                        .get(&name)
                        .copied()
                        .ok_or_else(|| VmError::MissingBinding(name))?;
                    self.stack.push(val);
                }

                Opcode::LoadField => {
                    let name_idx = self.read_u16_op()?;
                    let field_name = self.const_string(name_idx)?;
                    let target = self.pop()?;
                    let r = target
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("LoadField requires an object"))?;
                    let val = match self.heap.get(r) {
                        Some(HeapObject::Instance(inst)) => inst
                            .fields
                            .get(&field_name)
                            .copied()
                            .ok_or_else(|| VmError::MissingField(field_name))?,
                        Some(HeapObject::Module(m)) => m
                            .members
                            .get(&field_name)
                            .copied()
                            .ok_or_else(|| VmError::MissingField(field_name))?,
                        _ => return Err(VmError::TypeMismatch("LoadField target not an Instance or Module")),
                    };
                    self.stack.push(val);
                }
                Opcode::StoreField => {
                    let name_idx = self.read_u16_op()?;
                    let field_name = self.const_string(name_idx)?;
                    let new_val = self.pop()?;
                    let target = self.pop()?;
                    let r = target
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("StoreField requires an Instance"))?;
                    match self.heap.get_mut(r) {
                        Some(HeapObject::Instance(inst)) => {
                            if !inst.fields.contains_key(&field_name) {
                                return Err(VmError::MissingField(field_name));
                            }
                            inst.fields.insert(field_name, new_val);
                        }
                        _ => return Err(VmError::TypeMismatch("StoreField target not an Instance")),
                    }
                    self.stack.push(Value::Unit);
                }

                Opcode::Add => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x.wrapping_add(y)),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x.wrapping_add(y)),
                        (Value::Float(x), Value::Float(y)) => Value::Float(x + y),
                        (Value::Obj(_), Value::Obj(_)) => {
                            let sa = self.expect_str(a)?;
                            let sb = self.expect_str(b)?;
                            let r = self.heap.alloc(HeapObject::Str(format!("{sa}{sb}")));
                            Value::Obj(r)
                        }
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `+`")),
                    };
                    self.stack.push(res);
                }
                Opcode::Sub => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x.wrapping_sub(y)),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x.wrapping_sub(y)),
                        (Value::Float(x), Value::Float(y)) => Value::Float(x - y),
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `-`")),
                    };
                    self.stack.push(res);
                }
                Opcode::Mul => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x.wrapping_mul(y)),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x.wrapping_mul(y)),
                        (Value::Float(x), Value::Float(y)) => Value::Float(x * y),
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `*`")),
                    };
                    self.stack.push(res);
                }
                Opcode::Div => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => {
                            if y == 0 {
                                return Err(VmError::DivisionByZero);
                            }
                            Value::Int(x.wrapping_div(y))
                        }
                        (Value::Uint(x), Value::Uint(y)) => {
                            if y == 0 {
                                return Err(VmError::DivisionByZero);
                            }
                            Value::Uint(x / y)
                        }
                        (Value::Float(x), Value::Float(y)) => {
                            if y == 0.0 {
                                return Err(VmError::DivisionByZero);
                            }
                            Value::Float(x / y)
                        }
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `/`")),
                    };
                    self.stack.push(res);
                }
                Opcode::Eq => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let eq = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => x == y,
                        (Value::Uint(x), Value::Uint(y)) => x == y,
                        (Value::Float(x), Value::Float(y)) => x == y,
                        (Value::Bool(x), Value::Bool(y)) => x == y,
                        (Value::Unit, Value::Unit) => true,
                        (Value::Obj(r1), Value::Obj(r2)) => {
                            if r1 == r2 {
                                true
                            } else if let (Some(HeapObject::Str(s1)), Some(HeapObject::Str(s2))) =
                                (self.heap.get(r1), self.heap.get(r2))
                            {
                                s1 == s2
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };
                    self.stack.push(Value::Bool(eq));
                }
                Opcode::Lt => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let lt = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => x < y,
                        (Value::Uint(x), Value::Uint(y)) => x < y,
                        (Value::Float(x), Value::Float(y)) => x < y,
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `<`")),
                    };
                    self.stack.push(Value::Bool(lt));
                }
                Opcode::Not => {
                    let v = self.pop()?;
                    match v {
                        Value::Bool(b) => self.stack.push(Value::Bool(!b)),
                        _ => return Err(VmError::TypeMismatch("`!` requires Bool")),
                    }
                }

                Opcode::BitAnd => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x & y),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x & y),
                        _ => return Err(VmError::TypeMismatch("`&` requires Int or Uint")),
                    };
                    self.stack.push(res);
                }
                Opcode::BitOr => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x | y),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x | y),
                        _ => return Err(VmError::TypeMismatch("`|` requires Int or Uint")),
                    };
                    self.stack.push(res);
                }
                Opcode::BitXor => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let res = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x ^ y),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x ^ y),
                        _ => return Err(VmError::TypeMismatch("`^` requires Int or Uint")),
                    };
                    self.stack.push(res);
                }
                Opcode::BitNot => {
                    let a = self.pop()?;
                    let res = match a {
                        Value::Int(x) => Value::Int(!x),
                        Value::Uint(x) => Value::Uint(!x),
                        _ => return Err(VmError::TypeMismatch("`~` requires Int or Uint")),
                    };
                    self.stack.push(res);
                }
                Opcode::Shl => {
                    let shift_val = self.pop()?;
                    let lhs = self.pop()?;
                    let shift = match shift_val {
                        Value::Int(n) => {
                            if !(0..64).contains(&n) {
                                return Err(VmError::InvalidShift(n));
                            }
                            n as u32
                        }
                        Value::Uint(n) => {
                            if n >= 64 {
                                return Err(VmError::InvalidShift(n as i64));
                            }
                            n as u32
                        }
                        _ => return Err(VmError::TypeMismatch("shift count must be Int or Uint")),
                    };
                    let res = match lhs {
                        Value::Int(x) => Value::Int(x << shift),
                        Value::Uint(x) => Value::Uint(x << shift),
                        _ => return Err(VmError::TypeMismatch("`<<` requires Int or Uint")),
                    };
                    self.stack.push(res);
                }
                Opcode::Shr => {
                    let shift_val = self.pop()?;
                    let lhs = self.pop()?;
                    let shift = match shift_val {
                        Value::Int(n) => {
                            if !(0..64).contains(&n) {
                                return Err(VmError::InvalidShift(n));
                            }
                            n as u32
                        }
                        Value::Uint(n) => {
                            if n >= 64 {
                                return Err(VmError::InvalidShift(n as i64));
                            }
                            n as u32
                        }
                        _ => return Err(VmError::TypeMismatch("shift count must be Int or Uint")),
                    };
                    let res = match lhs {
                        Value::Int(x) => Value::Int(x >> shift),
                        Value::Uint(x) => Value::Uint(x >> shift),
                        _ => return Err(VmError::TypeMismatch("`>>` requires Int or Uint")),
                    };
                    self.stack.push(res);
                }

                Opcode::MakeFunction => {
                    let const_idx = self.read_u16_op()?;
                    let func = {
                        let chunk = self.current_chunk()?;
                        match chunk.constants.get(const_idx as usize) {
                            Some(ConstValue::Function(f)) => f.clone(),
                            _ => return Err(VmError::InvalidConstant(const_idx)),
                        }
                    };
                    let r = self.heap.alloc(HeapObject::Function(FunctionObj {
                        function: func,
                    }));
                    self.stack.push(Value::Obj(r));
                }
                Opcode::MakeClosure => {
                    let upvalue_count = self.read_u16_op()? as usize;
                    let fn_val = self.pop()?;
                    let target_fn_ref = fn_val.as_gc_ref().ok_or(VmError::NotCallable)?;
                    match self.heap.get(target_fn_ref) {
                        Some(HeapObject::Function(_)) => {}
                        _ => {
                            return Err(VmError::TypeMismatch(
                                "MakeClosure requires a FunctionObj reference",
                            ))
                        }
                    }

                    let mut raw_captures = Vec::with_capacity(upvalue_count);
                    for _ in 0..upvalue_count {
                        raw_captures.push(self.pop()?);
                    }
                    raw_captures.reverse();

                    let mut upvalues = Vec::with_capacity(upvalue_count);
                    for cap_val in raw_captures {
                        if let Some(cap_ref) = cap_val.as_gc_ref() {
                            if matches!(self.heap.get(cap_ref), Some(HeapObject::Upvalue(_))) {
                                upvalues.push(cap_ref);
                                continue;
                            }
                        }
                        let cell_ref = self
                            .heap
                            .alloc(HeapObject::Upvalue(UpvalueObj { value: cap_val }));
                        upvalues.push(cell_ref);
                    }

                    let closure_ref = self.heap.alloc(HeapObject::Closure(ClosureObj {
                        function_ref: target_fn_ref,
                        upvalues,
                    }));
                    self.stack.push(Value::Obj(closure_ref));
                }
                Opcode::MakeStruct => {
                    let field_count = self.read_u16_op()? as usize;
                    let mut pairs = Vec::with_capacity(field_count);
                    for _ in 0..field_count {
                        let name_val = self.pop()?;
                        let field_val = self.pop()?;
                        let field_name = self.expect_str(name_val)?;
                        let field_ref = field_val
                            .as_gc_ref()
                            .ok_or(VmError::TypeMismatch("MakeStruct field must be GcRef"))?;
                        pairs.push((field_name, field_ref));
                    }

                    let mut fields = BTreeMap::new();
                    for (k, v) in pairs.into_iter().rev() {
                        if fields.insert(k.clone(), v).is_some() {
                            return Err(VmError::MissingField(format!("duplicate field `{k}`")));
                        }
                    }

                    let r = self
                        .heap
                        .alloc(HeapObject::Struct(StructObj { fields }));
                    self.stack.push(Value::Obj(r));
                }
                Opcode::MakeEnum => {
                    let variant_count = self.read_u16_op()? as usize;
                    let mut pairs = Vec::with_capacity(variant_count);
                    for _ in 0..variant_count {
                        let name_val = self.pop()?;
                        let var_val = self.pop()?;
                        let tag = self.expect_str(name_val)?;
                        let var_ref = var_val
                            .as_gc_ref()
                            .ok_or(VmError::TypeMismatch("MakeEnum variant must be GcRef"))?;
                        pairs.push((tag, var_ref));
                    }

                    let mut variants = BTreeMap::new();
                    for (k, v) in pairs.into_iter().rev() {
                        if variants.insert(k.clone(), v).is_some() {
                            return Err(VmError::MissingField(format!("duplicate variant `{k}`")));
                        }
                    }

                    let r = self
                        .heap
                        .alloc(HeapObject::Enum(EnumObj { variants }));
                    self.stack.push(Value::Obj(r));
                }
                Opcode::MakeInstance => {
                    let field_count = self.read_u16_op()? as usize;
                    let mut pairs = Vec::with_capacity(field_count);
                    for _ in 0..field_count {
                        let val = self.pop()?;
                        let key_val = self.pop()?;
                        let key = self.expect_str(key_val)?;
                        pairs.push((key, val));
                    }
                    let schema_val = self.pop()?;
                    let struct_ref = schema_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("MakeInstance requires Struct schema"))?;

                    let expected_keys: BTreeSet<String> = match self.heap.get(struct_ref) {
                        Some(HeapObject::Struct(s)) => s.fields.keys().cloned().collect(),
                        _ => return Err(VmError::TypeMismatch("MakeInstance schema is not Struct")),
                    };

                    let mut fields = BTreeMap::new();
                    for (k, v) in pairs.into_iter().rev() {
                        if fields.insert(k.clone(), v).is_some() {
                            return Err(VmError::MissingField(format!("duplicate field `{k}`")));
                        }
                    }

                    if fields.len() != expected_keys.len()
                        || !expected_keys.iter().all(|k| fields.contains_key(k))
                    {
                        return Err(VmError::MissingField(
                            "instance fields do not match Struct schema".to_string(),
                        ));
                    }

                    let r = self.heap.alloc(HeapObject::Instance(InstanceObj {
                        struct_ref,
                        fields,
                    }));
                    self.stack.push(Value::Obj(r));
                }
                Opcode::MakeVariant => {
                    let field_count = self.read_u16_op()? as usize;
                    let mut payload_pairs = Vec::with_capacity(field_count);
                    for _ in 0..field_count {
                        let val = self.pop()?;
                        let key_val = self.pop()?;
                        let key = self.expect_str(key_val)?;
                        payload_pairs.push((key, val));
                    }
                    let tag_val = self.pop()?;
                    let tag = self.expect_str(tag_val)?;
                    let enum_val = self.pop()?;
                    let enum_type_ref = enum_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("MakeVariant requires Enum schema"))?;

                    match self.heap.get(enum_type_ref) {
                        Some(HeapObject::Enum(e)) => {
                            if !e.variants.contains_key(&tag) {
                                return Err(VmError::MissingField(tag));
                            }
                        }
                        _ => return Err(VmError::TypeMismatch("MakeVariant schema is not Enum")),
                    }

                    let mut payload = BTreeMap::new();
                    for (k, v) in payload_pairs.into_iter().rev() {
                        payload.insert(k, v);
                    }

                    let r = self.heap.alloc(HeapObject::Variant(VariantObj {
                        enum_type_ref,
                        tag,
                        payload,
                    }));
                    self.stack.push(Value::Obj(r));
                }
                Opcode::MakeModule => {
                    let binding_count = self.read_u16_op()? as usize;
                    let mut entries = Vec::with_capacity(binding_count);
                    for _ in 0..binding_count {
                        let val = self.pop()?;
                        let key_val = self.pop()?;
                        let key = self.expect_str(key_val)?;
                        entries.push((key, val));
                    }

                    let mut bindings = BTreeMap::new();
                    for (k, v) in entries.into_iter().rev() {
                        bindings.insert(k, v);
                    }

                    let r = self.heap.alloc(HeapObject::Module(ModuleObj {
                        members: bindings,
                    }));
                    self.stack.push(Value::Obj(r));
                }
                Opcode::GetVariantField => {
                    let name_idx = self.read_u16_op()?;
                    let field_name = self.const_string(name_idx)?;
                    let v_val = self.pop()?;
                    let r = v_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("GetVariantField requires Variant"))?;
                    let val = match self.heap.get(r) {
                        Some(HeapObject::Variant(vr)) => vr
                            .payload
                            .get(&field_name)
                            .copied()
                            .ok_or_else(|| VmError::MissingField(field_name))?,
                        _ => return Err(VmError::TypeMismatch("GetVariantField requires Variant")),
                    };
                    self.stack.push(val);
                }
                Opcode::TypeOf => {
                    let v = self.pop()?;
                    let ty = self.infer_type(v)?;
                    let r = self.heap.alloc(HeapObject::Type(ty));
                    self.stack.push(Value::Obj(r));
                }
                Opcode::LoadCapture => {
                    let uv_idx = self.read_u16_op()? as usize;
                    let callee_ref = self.frames.last().ok_or(VmError::InvalidIp)?.callee_ref;
                    let uv_ref = match self.heap.get(callee_ref) {
                        Some(HeapObject::Closure(c)) => *c
                            .upvalues
                            .get(uv_idx)
                            .ok_or(VmError::InvalidUpvalue(uv_idx))?,
                        _ => return Err(VmError::TypeMismatch("LoadCapture outside Closure")),
                    };
                    let val = match self.heap.get(uv_ref) {
                        Some(HeapObject::Upvalue(uv)) => uv.value,
                        _ => return Err(VmError::TypeMismatch("invalid Upvalue reference")),
                    };
                    self.stack.push(val);
                }
                Opcode::StoreCapture => {
                    let uv_idx = self.read_u16_op()? as usize;
                    let new_val = self.pop()?;
                    let callee_ref = self.frames.last().ok_or(VmError::InvalidIp)?.callee_ref;
                    let uv_ref = match self.heap.get(callee_ref) {
                        Some(HeapObject::Closure(c)) => *c
                            .upvalues
                            .get(uv_idx)
                            .ok_or(VmError::InvalidUpvalue(uv_idx))?,
                        _ => return Err(VmError::TypeMismatch("StoreCapture outside Closure")),
                    };
                    match self.heap.get_mut(uv_ref) {
                        Some(HeapObject::Upvalue(uv)) => uv.value = new_val,
                        _ => return Err(VmError::TypeMismatch("invalid Upvalue reference")),
                    }
                    self.stack.push(Value::Unit);
                }

                Opcode::Jump => {
                    let target = self.read_u16_op()? as usize;
                    let code_len = self.current_chunk()?.code.len();
                    if target > code_len {
                        return Err(VmError::InvalidJump(target));
                    }
                    self.frames.last_mut().ok_or(VmError::InvalidIp)?.ip = target;
                }
                Opcode::JumpIfFalse => {
                    let target = self.read_u16_op()? as usize;
                    let cond = self.pop()?;
                    let flag = match cond {
                        Value::Bool(b) => b,
                        _ => return Err(VmError::TypeMismatch("JumpIfFalse requires Bool")),
                    };
                    if !flag {
                        let code_len = self.current_chunk()?.code.len();
                        if target > code_len {
                            return Err(VmError::InvalidJump(target));
                        }
                        self.frames.last_mut().ok_or(VmError::InvalidIp)?.ip = target;
                    }
                }
                Opcode::MatchTag => {
                    let tag_idx = self.read_u16_op()?;
                    let expected_tag = self.const_string(tag_idx)?;
                    let v_val = self.pop()?;
                    let r = v_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("MatchTag requires Variant"))?;
                    let matched = match self.heap.get(r) {
                        Some(HeapObject::Variant(vr)) => vr.tag == expected_tag,
                        _ => return Err(VmError::TypeMismatch("MatchTag requires Variant")),
                    };
                    self.stack.push(Value::Bool(matched));
                }

                Opcode::Call => {
                    let arg_count = self.read_u16_op()? as usize;
                    if self.stack.len() < arg_count + 1 {
                        return Err(VmError::StackUnderflow);
                    }
                    let split_at = self.stack.len() - arg_count;
                    let args: Vec<Value> = self.stack.drain(split_at..).collect();
                    let callee_val = self.pop()?;
                    let callee_ref = callee_val.as_gc_ref().ok_or(VmError::NotCallable)?;

                    let fn_ref = match self.heap.get(callee_ref) {
                        Some(HeapObject::Function(_)) => callee_ref,
                        Some(HeapObject::Closure(c)) => c.function_ref,
                        _ => return Err(VmError::NotCallable),
                    };

                    let expected_arity = match self.heap.get(fn_ref) {
                        Some(HeapObject::Function(f)) => f.function.arity(),
                        _ => return Err(VmError::NotCallable),
                    };

                    if args.len() != expected_arity {
                        return Err(VmError::ArityMismatch {
                            expected: expected_arity,
                            got: args.len(),
                        });
                    }

                    let base_slot = self.locals.len();
                    self.locals.extend(args);
                    self.frames.push(CallFrame {
                        callee_ref,
                        function_ref: fn_ref,
                        ip: 0,
                        base_slot,
                    });
                }
                Opcode::Return => {
                    let ret_val = self.pop()?;
                    let frame = self.frames.pop().ok_or(VmError::InvalidIp)?;
                    self.locals.truncate(frame.base_slot);
                    if self.frames.is_empty() {
                        return Ok(ret_val);
                    }
                    self.stack.push(ret_val);
                }

                Opcode::Halt => {
                    let top = self.stack.pop().unwrap_or(Value::Unit);
                    self.frames.clear();
                    return Ok(top);
                }
            }
        }

        Ok(Value::Unit)
    }

    fn const_string(&self, idx: u16) -> Result<String, VmError> {
        let chunk = self.current_chunk()?;
        match chunk.constants.get(idx as usize) {
            Some(ConstValue::Str(s)) => Ok(s.clone()),
            _ => Err(VmError::InvalidConstant(idx)),
        }
    }
}