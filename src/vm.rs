//! Call frame metadata for active function and closure invocations.
//! Core stack-based virtual machine for executing Koma bytecode chunks.

use std::collections::BTreeMap;

use crate::bytecode::Chunk;
use crate::bytecode::Opcode;
use crate::memory::GcRef;
use crate::memory::GcHeap;
use crate::runtime::{
    CallableType, ClosureObj, ConstValue, EnumObj, EnumType, Function, FunctionObj, HeapObject,
    InstanceObj, ModuleObj, StructObj, StructType, Type, Value, VariantObj,
};

/// Represents a single active invocation frame on the VM call stack.
#[derive(Debug, Clone)]
pub struct CallFrame {
    /// Heap reference to the called [`crate::runtime::value::FunctionObj`] or [`crate::runtime::value::ClosureObj`].
    pub callee_ref: GcRef,
    /// Heap reference to the underlying [`crate::runtime::value::FunctionObj`] executing instructions.
    pub function_ref: GcRef,
    /// Next instruction pointer offset inside the function's [`crate::bytecode::chunk::Chunk`].
    pub ip: usize,
    /// Base offset in the VM's local variable table for this frame.
    pub base_slot: usize,
}

/// Explicit runtime error returned by [`KomaVm`] without stack unwinding exceptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmError {
    /// Encountered an unknown opcode byte.
    InvalidOpcode(u8),
    /// Reached end of bytecode stream while expecting an opcode or operand.
    UnexpectedEndOfBytecode,
    /// Popped or indexed below the available stack/frame depth.
    StackUnderflow,
    /// Operation received a value or heap object of an incompatible kind.
    TypeMismatch(&'static str),
    /// Attempted division by zero on an integer or float.
    DivisionByZero,
    /// Referenced a [`GcRef`] that does not point to a live object.
    InvalidHeapRef(GcRef),
    /// Looked up a global/module binding that does not exist.
    MissingBinding(String),
    /// Looked up a missing field or variant payload member.
    MissingField(String),
    /// Argument count did not match callee arity.
    ArityMismatch {
        /// Expected argument count.
        expected: usize,
        /// Provided argument count.
        found: usize,
    },
    /// Attempted to invoke a non-function/non-closure value.
    NotCallable,
    /// Jump target exceeded bytecode length.
    InvalidJumpTarget(usize),
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidOpcode(b) => write!(f, "invalid opcode 0x{b:02X}"),
            Self::UnexpectedEndOfBytecode => write!(f, "unexpected end of bytecode"),
            Self::StackUnderflow => write!(f, "operand stack underflow"),
            Self::TypeMismatch(msg) => write!(f, "type mismatch: {msg}"),
            Self::DivisionByZero => write!(f, "integer or float division by zero"),
            Self::InvalidHeapRef(r) => write!(f, "invalid heap reference {}", r.0),
            Self::MissingBinding(name) => write!(f, "unbound name `{name}`"),
            Self::MissingField(field) => write!(f, "missing field `{field}`"),
            Self::ArityMismatch { expected, found } => {
                write!(f, "expected {expected} arguments, got {found}")
            }
            Self::NotCallable => write!(f, "attempted to call non-function value"),
            Self::InvalidJumpTarget(ip) => write!(f, "invalid jump target ip={ip}"),
        }
    }
}

impl std::error::Error for VmError {}

/// Bytecode virtual machine executing Koma chunks over a garbage-collected heap.
pub struct KomaVm {
    /// Garbage-collected object heap.
    pub heap: GcHeap,
    /// Operand evaluation stack.
    pub stack: Vec<Value>,
    /// Active call frames.
    pub frames: Vec<CallFrame>,
    /// Global and module-level `:=` bindings.
    pub globals: BTreeMap<String, Value>,
    /// Flat local slot storage indexed by `CallFrame::base_slot + slot`.
    locals: Vec<Value>,
}

impl Default for KomaVm {
    fn default() -> Self {
        Self::new()
    }
}

impl KomaVm {
    /// Creates a new [`KomaVm`] with empty stacks, frames, globals, and heap.
    pub fn new() -> Self {
        Self {
            heap: GcHeap::default(),
            stack: Vec::with_capacity(256),
            frames: Vec::with_capacity(64),
            globals: BTreeMap::new(),
            locals: Vec::with_capacity(256),
        }
    }

    /// Executes an entry [`Chunk`] and returns its resulting [`Value`] or a [`VmError`].
    pub fn execute_chunk(&mut self, entry_chunk: Chunk) -> Result<Value, VmError> {
        let entry_name = entry_chunk.name.clone();
        let entry_fn = Function {
            arity: 0,
            chunk: entry_chunk,
            signature: CallableType {
                arity: 0,
                param_types: Vec::new(),
                return_type: Box::new(Type::Unit),
            },
        };
        let entry_fn_ref = self.heap.alloc(HeapObject::Function(FunctionObj {
            name: entry_name,
            function: entry_fn,
        }));

        self.frames.push(CallFrame {
            callee_ref: entry_fn_ref,
            function_ref: entry_fn_ref,
            ip: 0,
            base_slot: 0,
        });

        let result = self.run_loop();
        self.maybe_collect_gc();
        result
    }

    fn run_loop(&mut self) -> Result<Value, VmError> {
        loop {
            let frame_idx = self.frames.len().checked_sub(1).ok_or(VmError::StackUnderflow)?;
            let function_ref = self.frames[frame_idx].function_ref;
            let ip = self.frames[frame_idx].ip;
            let base_slot = self.frames[frame_idx].base_slot;

            let func_clone = {
                let obj = self
                    .heap
                    .get(function_ref)
                    .ok_or(VmError::InvalidHeapRef(function_ref))?;
                match obj {
                    HeapObject::Function(f) => f.function.clone(),
                    _ => return Err(VmError::NotCallable),
                }
            };

            let raw_op = *func_clone
                .chunk
                .code
                .get(ip)
                .ok_or(VmError::UnexpectedEndOfBytecode)?;
            let op = Opcode::from_u8(raw_op).ok_or(VmError::InvalidOpcode(raw_op))?;
            self.frames[frame_idx].ip = ip + 1;

            match op {
                Opcode::Const => {
                    let idx = self.read_u16_from_frame(frame_idx)?;
                    let constant = func_clone
                        .chunk
                        .constants
                        .get(idx as usize)
                        .cloned()
                        .ok_or(VmError::MissingBinding(format!("const#{idx}")))?;
                    let val = self.materialize_constant(constant);
                    self.stack.push(val);
                }
                Opcode::Pop => {
                    self.pop()?;
                }
                Opcode::Dup => {
                    let top = *self.stack.last().ok_or(VmError::StackUnderflow)?;
                    self.stack.push(top);
                }
                Opcode::StoreLocal => {
                    let slot = self.read_u16_from_frame(frame_idx)? as usize;
                    let val = self.pop()?;
                    let target = base_slot + slot;
                    if self.locals.len() <= target {
                        self.locals.resize(target + 1, Value::Unit);
                    }
                    self.locals[target] = val;
                    self.stack.push(Value::Unit);
                }
                Opcode::LoadLocal => {
                    let slot = self.read_u16_from_frame(frame_idx)? as usize;
                    let target = base_slot + slot;
                    let val = *self.locals.get(target).unwrap_or(&Value::Unit);
                    self.stack.push(val);
                }
                Opcode::StoreGlobal => {
                    let name_idx = self.read_u16_from_frame(frame_idx)?;
                    let name = self.read_string_constant(&func_clone.chunk, name_idx)?;
                    let val = self.pop()?;
                    self.globals.insert(name, val);
                    self.stack.push(Value::Unit);
                }
                Opcode::LoadGlobal => {
                    let name_idx = self.read_u16_from_frame(frame_idx)?;
                    let name = self.read_string_constant(&func_clone.chunk, name_idx)?;
                    let val = self
                        .globals
                        .get(&name)
                        .copied()
                        .ok_or_else(|| VmError::MissingBinding(name.clone()))?;
                    self.stack.push(val);
                }
                Opcode::LoadField => {
                    let field_idx = self.read_u16_from_frame(frame_idx)?;
                    let field = self.read_string_constant(&func_clone.chunk, field_idx)?;
                    let target_val = self.pop()?;
                    let gc_ref = target_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("expected instance or module"))?;
                    let resolved = match self.heap.get(gc_ref).ok_or(VmError::InvalidHeapRef(gc_ref))?
                    {
                        HeapObject::Instance(inst) => *inst
                            .fields
                            .get(&field)
                            .ok_or_else(|| VmError::MissingField(field.clone()))?,
                        HeapObject::Module(m) => *m
                            .bindings
                            .get(&field)
                            .ok_or_else(|| VmError::MissingField(field.clone()))?,
                        _ => {
                            return Err(VmError::TypeMismatch(
                                "LoadField requires an instance or module",
                            ))
                        }
                    };
                    self.stack.push(resolved);
                }
                Opcode::StoreField => {
                    let field_idx = self.read_u16_from_frame(frame_idx)?;
                    let field = self.read_string_constant(&func_clone.chunk, field_idx)?;
                    let new_val = self.pop()?;
                    let target_val = self.pop()?;
                    let gc_ref = target_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("expected instance"))?;
                    match self
                        .heap
                        .get_mut(gc_ref)
                        .ok_or(VmError::InvalidHeapRef(gc_ref))?
                    {
                        HeapObject::Instance(inst) => {
                            inst.fields.insert(field, new_val);
                            self.stack.push(Value::Unit);
                        }
                        _ => return Err(VmError::TypeMismatch("StoreField requires an instance")),
                    }
                }
                Opcode::Add => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x.wrapping_add(y)),
                        (Value::Float(x), Value::Float(y)) => Value::Float(x + y),
                        (Value::Obj(ra), Value::Obj(rb)) => {
                            let sa = match self.heap.get(ra) {
                                Some(HeapObject::Str(s)) => s.clone(),
                                _ => return Err(VmError::TypeMismatch("expected string")),
                            };
                            let sb = match self.heap.get(rb) {
                                Some(HeapObject::Str(s)) => s.clone(),
                                _ => return Err(VmError::TypeMismatch("expected string")),
                            };
                            Value::Obj(self.heap.alloc(HeapObject::Str(sa + &sb)))
                        }
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `+`")),
                    };
                    self.stack.push(out);
                }
                Opcode::Sub => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x.wrapping_sub(y)),
                        (Value::Float(x), Value::Float(y)) => Value::Float(x - y),
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `-`")),
                    };
                    self.stack.push(out);
                }
                Opcode::Mul => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x.wrapping_mul(y)),
                        (Value::Float(x), Value::Float(y)) => Value::Float(x * y),
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `*`")),
                    };
                    self.stack.push(out);
                }
                Opcode::Div => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => {
                            if y == 0 {
                                return Err(VmError::DivisionByZero);
                            }
                            Value::Int(x / y)
                        }
                        (Value::Float(x), Value::Float(y)) => {
                            if y == 0.0 {
                                return Err(VmError::DivisionByZero);
                            }
                            Value::Float(x / y)
                        }
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `/`")),
                    };
                    self.stack.push(out);
                }
                Opcode::Eq => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let equal = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => x == y,
                        (Value::Float(x), Value::Float(y)) => x == y,
                        (Value::Bool(x), Value::Bool(y)) => x == y,
                        (Value::Unit, Value::Unit) => true,
                        (Value::Obj(ra), Value::Obj(rb)) => ra == rb,
                        _ => false,
                    };
                    self.stack.push(Value::Bool(equal));
                }
                Opcode::Lt => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let less = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => x < y,
                        (Value::Float(x), Value::Float(y)) => x < y,
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `<`")),
                    };
                    self.stack.push(Value::Bool(less));
                }
                Opcode::Not => {
                    let v = self.pop()?;
                    match v {
                        Value::Bool(b) => self.stack.push(Value::Bool(!b)),
                        _ => return Err(VmError::TypeMismatch("expected Bool for `!`")),
                    }
                }
                Opcode::BitAnd => {
                    let b = self.pop_int()?;
                    let a = self.pop_int()?;
                    self.stack.push(Value::Int(a & b));
                }
                Opcode::BitOr => {
                    let b = self.pop_int()?;
                    let a = self.pop_int()?;
                    self.stack.push(Value::Int(a | b));
                }
                Opcode::BitXor => {
                    let b = self.pop_int()?;
                    let a = self.pop_int()?;
                    self.stack.push(Value::Int(a ^ b));
                }
                Opcode::BitNot => {
                    let a = self.pop_int()?;
                    self.stack.push(Value::Int(!a));
                }
                Opcode::Shl => {
                    let b = self.pop_int()?;
                    let a = self.pop_int()?;
                    let shift = u32::try_from(b).unwrap_or(64);
                    self.stack.push(Value::Int(a.wrapping_shl(shift)));
                }
                Opcode::Shr => {
                    let b = self.pop_int()?;
                    let a = self.pop_int()?;
                    let shift = u32::try_from(b).unwrap_or(64);
                    self.stack.push(Value::Int(a.wrapping_shr(shift)));
                }
                Opcode::MakeFunction => {
                    let proto_idx = self.read_u16_from_frame(frame_idx)?;
                    let fn_const = match func_clone.chunk.constants.get(proto_idx as usize) {
                        Some(ConstValue::Function(f)) => f.clone(),
                        _ => return Err(VmError::TypeMismatch("expected Function constant")),
                    };
                    let fn_ref = self.heap.alloc(HeapObject::Function(FunctionObj {
                        name: fn_const.chunk.name.clone(),
                        function: fn_const,
                    }));
                    self.stack.push(Value::Obj(fn_ref));
                }
                Opcode::MakeClosure => {
                    let capture_count = self.read_u16_from_frame(frame_idx)? as usize;
                    let fn_val = self.pop()?;
                    let function_ref = fn_val.as_gc_ref().ok_or(VmError::NotCallable)?;
                    match self.heap.get(function_ref) {
                        Some(HeapObject::Function(_)) => {}
                        _ => {
                            return Err(VmError::TypeMismatch(
                                "MakeClosure requires a FunctionObj reference",
                            ))
                        }
                    }
                    let mut captures = Vec::with_capacity(capture_count);
                    for _ in 0..capture_count {
                        captures.push(self.pop()?);
                    }
                    captures.reverse();
                    let closure_ref = self.heap.alloc(HeapObject::Closure(ClosureObj {
                        function_ref,
                        captures,
                    }));
                    self.stack.push(Value::Obj(closure_ref));
                }
                Opcode::MakeStruct => {
                    let field_count = self.read_u16_from_frame(frame_idx)? as usize;
                    let mut fields = BTreeMap::new();
                    for _ in 0..field_count {
                        let ref_val = self.pop()?;
                        let field_ref = ref_val
                            .as_gc_ref()
                            .ok_or(VmError::TypeMismatch("struct field schema must be GcRef"))?;
                        let name_val = self.pop()?;
                        let name = self.extract_str_from_value(name_val)?;
                        fields.insert(name, field_ref);
                    }
                    let name_val = self.pop()?;
                    let name = self.extract_str_from_value(name_val)?;
                    let struct_ref = self.heap.alloc(HeapObject::Struct(StructObj {
                        name,
                        fields,
                    }));
                    self.stack.push(Value::Obj(struct_ref));
                }
                Opcode::MakeEnum => {
                    let variant_count = self.read_u16_from_frame(frame_idx)? as usize;
                    let mut variants = BTreeMap::new();
                    for _ in 0..variant_count {
                        let ref_val = self.pop()?;
                        let var_ref = ref_val
                            .as_gc_ref()
                            .ok_or(VmError::TypeMismatch("enum variant must be GcRef"))?;
                        let name_val = self.pop()?;
                        let name = self.extract_str_from_value(name_val)?;
                        variants.insert(name, var_ref);
                    }
                    let name_val = self.pop()?;
                    let name = self.extract_str_from_value(name_val)?;
                    let enum_ref = self.heap.alloc(HeapObject::Enum(EnumObj {
                        name,
                        variants,
                    }));
                    self.stack.push(Value::Obj(enum_ref));
                }
                Opcode::MakeInstance => {
                    let field_count = self.read_u16_from_frame(frame_idx)? as usize;
                    let mut fields = BTreeMap::new();
                    for _ in 0..field_count {
                        let val = self.pop()?;
                        let key_val = self.pop()?;
                        let key = self.extract_str_from_value(key_val)?;
                        fields.insert(key, val);
                    }
                    let struct_val = self.pop()?;
                    let struct_ref = struct_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("expected Struct schema GcRef"))?;
                    match self.heap.get(struct_ref) {
                        Some(HeapObject::Struct(_)) => {}
                        _ => {
                            return Err(VmError::TypeMismatch(
                                "MakeInstance requires a Struct object",
                            ))
                        }
                    }
                    let inst_ref = self.heap.alloc(HeapObject::Instance(InstanceObj {
                        struct_ref,
                        fields,
                    }));
                    self.stack.push(Value::Obj(inst_ref));
                }
                Opcode::MakeVariant => {
                    let field_count = self.read_u16_from_frame(frame_idx)? as usize;
                    let mut payload = BTreeMap::new();
                    for _ in 0..field_count {
                        let val = self.pop()?;
                        let key_val = self.pop()?;
                        let key = self.extract_str_from_value(key_val)?;
                        payload.insert(key, val);
                    }
                    let tag_val = self.pop()?;
                    let tag = self.extract_str_from_value(tag_val)?;
                    let enum_val = self.pop()?;
                    let enum_type_ref = enum_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("expected Enum schema GcRef"))?;
                    match self.heap.get(enum_type_ref) {
                        Some(HeapObject::Enum(_)) => {}
                        _ => {
                            return Err(VmError::TypeMismatch(
                                "MakeVariant requires an Enum object",
                            ))
                        }
                    }
                    let var_ref = self.heap.alloc(HeapObject::Variant(VariantObj {
                        enum_type_ref,
                        tag,
                        payload,
                    }));
                    self.stack.push(Value::Obj(var_ref));
                }
                Opcode::MakeModule => {
                    let entry_count = self.read_u16_from_frame(frame_idx)? as usize;
                    let mut bindings = BTreeMap::new();
                    for _ in 0..entry_count {
                        let val = self.pop()?;
                        let key_val = self.pop()?;
                        let key = self.extract_str_from_value(key_val)?;
                        bindings.insert(key, val);
                    }
                    let name_val = self.pop()?;
                    let name = self.extract_str_from_value(name_val)?;
                    let mod_ref = self.heap.alloc(HeapObject::Module(ModuleObj {
                        name,
                        bindings,
                    }));
                    self.stack.push(Value::Obj(mod_ref));
                }
                Opcode::GetVariantField => {
                    let field_idx = self.read_u16_from_frame(frame_idx)?;
                    let field = self.read_string_constant(&func_clone.chunk, field_idx)?;
                    let target_val = self.pop()?;
                    let gc_ref = target_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("expected variant value"))?;
                    let val = match self.heap.get(gc_ref).ok_or(VmError::InvalidHeapRef(gc_ref))?
                    {
                        HeapObject::Variant(v) => *v
                            .payload
                            .get(&field)
                            .ok_or_else(|| VmError::MissingField(field.clone()))?,
                        _ => {
                            return Err(VmError::TypeMismatch(
                                "GetVariantField requires a Variant object",
                            ))
                        }
                    };
                    self.stack.push(val);
                }
                Opcode::TypeOf => {
                    let top_val = *self.stack.last().ok_or(VmError::StackUnderflow)?;
                    let ty = self.infer_type(top_val)?;
                    let type_ref = self.heap.alloc(HeapObject::Type(ty));
                    self.stack.push(Value::Obj(type_ref));
                }
                Opcode::Jump => {
                    let target = self.read_u16_from_frame(frame_idx)? as usize;
                    if target > func_clone.chunk.code.len() {
                        return Err(VmError::InvalidJumpTarget(target));
                    }
                    self.frames[frame_idx].ip = target;
                }
                Opcode::JumpIfFalse => {
                    let target = self.read_u16_from_frame(frame_idx)? as usize;
                    let cond = self.pop()?;
                    match cond {
                        Value::Bool(false) => {
                            if target > func_clone.chunk.code.len() {
                                return Err(VmError::InvalidJumpTarget(target));
                            }
                            self.frames[frame_idx].ip = target;
                        }
                        Value::Bool(true) => {}
                        _ => return Err(VmError::TypeMismatch("condition must be Bool")),
                    }
                }
                Opcode::MatchTag => {
                    let tag_idx = self.read_u16_from_frame(frame_idx)?;
                    let expected_tag = self.read_string_constant(&func_clone.chunk, tag_idx)?;
                    let candidate = *self.stack.last().ok_or(VmError::StackUnderflow)?;
                    let gc_ref = candidate
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("expected variant for tag match"))?;
                    let matched = match self.heap.get(gc_ref) {
                        Some(HeapObject::Variant(v)) => v.tag == expected_tag,
                        _ => {
                            return Err(VmError::TypeMismatch("expected variant for tag match"))
                        }
                    };
                    self.stack.push(Value::Bool(matched));
                }
                Opcode::Call => {
                    let arg_count = self.read_u16_from_frame(frame_idx)? as usize;
                    if self.stack.len() < arg_count + 1 {
                        return Err(VmError::StackUnderflow);
                    }
                    let callee_idx = self.stack.len() - arg_count - 1;
                    let callee_val = self.stack[callee_idx];
                    let callee_ref = callee_val.as_gc_ref().ok_or(VmError::NotCallable)?;

                    let (function_ref, arity) = match self.heap.get(callee_ref) {
                        Some(HeapObject::Function(f)) => (callee_ref, f.function.arity),
                        Some(HeapObject::Closure(c)) => {
                            let fn_obj = self
                                .heap
                                .get(c.function_ref)
                                .ok_or(VmError::InvalidHeapRef(c.function_ref))?;
                            match fn_obj {
                                HeapObject::Function(f) => (c.function_ref, f.function.arity),
                                _ => return Err(VmError::NotCallable),
                            }
                        }
                        _ => return Err(VmError::NotCallable),
                    };

                    if arity != arg_count {
                        return Err(VmError::ArityMismatch {
                            expected: arity,
                            found: arg_count,
                        });
                    }

                    let new_base = self.locals.len();
                    for arg_offset in 0..arg_count {
                        let arg_val = self.stack[callee_idx + 1 + arg_offset];
                        self.locals.push(arg_val);
                    }
                    self.stack.truncate(callee_idx);
                    self.frames.push(CallFrame {
                        callee_ref,
                        function_ref,
                        ip: 0,
                        base_slot: new_base,
                    });
                }
                Opcode::Return => {
                    let ret_val = self.pop()?;
                    let finished = self.frames.pop().ok_or(VmError::StackUnderflow)?;
                    self.locals.truncate(finished.base_slot);
                    if self.frames.is_empty() {
                        return Ok(ret_val);
                    }
                    self.stack.push(ret_val);
                }
                Opcode::Halt => {
                    return Ok(self.stack.pop().unwrap_or(Value::Unit));
                }
            }

            self.maybe_collect_gc();
        }
    }

    fn materialize_constant(&mut self, constant: ConstValue) -> Value {
        match constant {
            ConstValue::Int(i) => Value::Int(i),
            ConstValue::Float(f) => Value::Float(f),
            ConstValue::Bool(b) => Value::Bool(b),
            ConstValue::Unit => Value::Unit,
            ConstValue::Str(s) => Value::Obj(self.heap.alloc(HeapObject::Str(s))),
            ConstValue::Function(func) => Value::Obj(self.heap.alloc(HeapObject::Function(
                FunctionObj {
                    name: func.chunk.name.clone(),
                    function: func,
                },
            ))),
            ConstValue::Type(ty) => Value::Obj(self.heap.alloc(HeapObject::Type(ty))),
        }
    }

    fn infer_type(&self, val: Value) -> Result<Type, VmError> {
        match val {
            Value::Int(_) => Ok(Type::Int),
            Value::Float(_) => Ok(Type::Float),
            Value::Bool(_) => Ok(Type::Bool),
            Value::Unit => Ok(Type::Unit),
            Value::Obj(r) => match self.heap.get(r).ok_or(VmError::InvalidHeapRef(r))? {
                HeapObject::Str(_) => Ok(Type::Str),
                HeapObject::Function(f) => Ok(Type::Callable(f.function.signature.clone())),
                HeapObject::Closure(c) => {
                    let fn_obj = self
                        .heap
                        .get(c.function_ref)
                        .ok_or(VmError::InvalidHeapRef(c.function_ref))?;
                    match fn_obj {
                        HeapObject::Function(f) => Ok(Type::Callable(f.function.signature.clone())),
                        _ => Err(VmError::NotCallable),
                    }
                }
                HeapObject::Struct(s) => Ok(Type::Struct(StructType {
                    fields: s
                        .fields
                        .keys()
                        .map(|k| (k.clone(), Type::Type))
                        .collect(),
                })),
                HeapObject::Enum(e) => Ok(Type::Enum(EnumType {
                    variants: e
                        .variants
                        .keys()
                        .map(|k| {
                            (
                                k.clone(),
                                StructType {
                                    fields: BTreeMap::new(),
                                },
                            )
                        })
                        .collect(),
                })),
                HeapObject::Instance(inst) => match self.heap.get(inst.struct_ref) {
                    Some(HeapObject::Struct(s)) => Ok(Type::Struct(StructType {
                        fields: s
                            .fields
                            .keys()
                            .map(|k| (k.clone(), Type::Type))
                            .collect(),
                    })),
                    _ => Ok(Type::Struct(StructType {
                        fields: BTreeMap::new(),
                    })),
                },
                HeapObject::Variant(vr) => match self.heap.get(vr.enum_type_ref) {
                    Some(HeapObject::Enum(e)) => Ok(Type::Enum(EnumType {
                        variants: e
                            .variants
                            .keys()
                            .map(|k| {
                                (
                                    k.clone(),
                                    StructType {
                                        fields: BTreeMap::new(),
                                    },
                                )
                            })
                            .collect(),
                    })),
                    _ => Ok(Type::Enum(EnumType {
                        variants: BTreeMap::new(),
                    })),
                },
                HeapObject::Module(_) => Ok(Type::Module),
                HeapObject::Type(_) => Ok(Type::Type),
            },
        }
    }

    fn extract_str_from_value(&self, val: Value) -> Result<String, VmError> {
        let gc_ref = val
            .as_gc_ref()
            .ok_or(VmError::TypeMismatch("expected string value"))?;
        match self.heap.get(gc_ref) {
            Some(HeapObject::Str(s)) => Ok(s.clone()),
            _ => Err(VmError::TypeMismatch("expected string object")),
        }
    }

    fn pop_int(&mut self) -> Result<i64, VmError> {
        match self.pop()? {
            Value::Int(i) => Ok(i),
            _ => Err(VmError::TypeMismatch("expected Int")),
        }
    }

    fn read_u16_from_frame(&mut self, frame_idx: usize) -> Result<u16, VmError> {
        let function_ref = self.frames[frame_idx].function_ref;
        let ip = self.frames[frame_idx].ip;
        let val = match self.heap.get(function_ref) {
            Some(HeapObject::Function(f)) => f
                .function
                .chunk
                .read_u16(ip)
                .ok_or(VmError::UnexpectedEndOfBytecode)?,
            _ => return Err(VmError::NotCallable),
        };
        self.frames[frame_idx].ip = ip + 2;
        Ok(val)
    }

    fn read_string_constant(&self, chunk: &Chunk, idx: u16) -> Result<String, VmError> {
        match chunk.constants.get(idx as usize) {
            Some(ConstValue::Str(s)) => Ok(s.clone()),
            _ => Err(VmError::TypeMismatch("expected string constant")),
        }
    }

    fn pop(&mut self) -> Result<Value, VmError> {
        self.stack.pop().ok_or(VmError::StackUnderflow)
    }

    fn collect_roots(&self) -> Vec<GcRef> {
        let mut roots = Vec::new();
        for v in &self.stack {
            if let Some(r) = v.as_gc_ref() {
                roots.push(r);
            }
        }
        for v in &self.locals {
            if let Some(r) = v.as_gc_ref() {
                roots.push(r);
            }
        }
        for v in self.globals.values() {
            if let Some(r) = v.as_gc_ref() {
                roots.push(r);
            }
        }
        for f in &self.frames {
            roots.push(f.callee_ref);
            roots.push(f.function_ref);
        }
        roots
    }

    fn maybe_collect_gc(&mut self) {
        if self.heap.should_collect() {
            let roots = self.collect_roots();
            self.heap.collect(&roots);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executes_function_struct_instance_variant_and_typeof() {
        let mut fn_chunk = Chunk::new("inc");
        fn_chunk.write_u8(Opcode::LoadLocal as u8, 1);
        fn_chunk.write_u16(0, 1);
        let one = fn_chunk.add_constant(ConstValue::Int(1)).unwrap();
        fn_chunk.write_u8(Opcode::Const as u8, 1);
        fn_chunk.write_u16(one, 1);
        fn_chunk.write_u8(Opcode::Add as u8, 1);
        fn_chunk.write_u8(Opcode::Return as u8, 1);

        let mut main = Chunk::new("main");
        let fn_idx = main
            .add_constant(ConstValue::Function(Function {
                arity: 1,
                chunk: fn_chunk,
                signature: CallableType {
                    arity: 1,
                    param_types: vec![Type::Int],
                    return_type: Box::new(Type::Int),
                },
            }))
            .unwrap();
        let fn_name = main.add_constant(ConstValue::Str("inc".into())).unwrap();
        let val_41 = main.add_constant(ConstValue::Int(41)).unwrap();

        main.write_u8(Opcode::Const as u8, 1);
        main.write_u16(fn_idx, 1);
        main.write_u8(Opcode::MakeFunction as u8, 1);
        main.write_u16(fn_idx, 1);
        main.write_u8(Opcode::StoreGlobal as u8, 1);
        main.write_u16(fn_name, 1);
        main.write_u8(Opcode::Pop as u8, 1);

        main.write_u8(Opcode::LoadGlobal as u8, 2);
        main.write_u16(fn_name, 2);
        main.write_u8(Opcode::Const as u8, 2);
        main.write_u16(val_41, 2);
        main.write_u8(Opcode::TypeOf as u8, 2);
        main.write_u8(Opcode::Pop as u8, 2);
        main.write_u8(Opcode::Call as u8, 2);
        main.write_u16(1, 2);
        main.write_u8(Opcode::Halt as u8, 2);

        let encoded = main.to_bytes().unwrap();
        let decoded = Chunk::from_bytes(&encoded).unwrap();

        let mut vm = KomaVm::new();
        let out = vm.execute_chunk(decoded).unwrap();
        assert_eq!(out, Value::Int(42));
    }
}