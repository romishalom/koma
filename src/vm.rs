//! Call frame metadata for active function and closure invocations.
//! Core stack-based virtual machine for executing Koma bytecode chunks.

use std::collections::BTreeMap;

use crate::bytecode::Chunk;
use crate::bytecode::Opcode;
use crate::memory::GcRef;
use crate::memory::GcHeap;
use crate::runtime::{
    CallableType, ClosureObj, ConstValue, EnumObj, EnumType, Function, FunctionObj, HeapObject,
    InstanceObj, ModuleObj, StructObj, StructType, Type, UpvalueObj, Value, VariantObj,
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

/// Explicit runtime error returned by [`KomaVm`] (no exceptions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmError {
    /// Encountered an unrecognized opcode byte.
    InvalidOpcode(u8),
    /// Reached end of bytecode stream prematurely.
    UnexpectedEndOfBytecode,
    /// Operand or call stack underflow.
    StackUnderflow,
    /// Value or heap object did not match expected type/kind.
    TypeMismatch(&'static str),
    /// Division by zero on `Int`, `Uint`, or `Float`.
    DivisionByZero,
    /// Shift count outside valid `0..64` range.
    InvalidShift(i128),
    /// Referenced an invalid or swept [`GcRef`].
    InvalidHeapRef(GcRef),
    /// Looked up an unbound global/module name.
    MissingBinding(String),
    /// Looked up a missing field, variant, or upvalue slot.
    MissingField(String),
    /// Argument count did not match function/closure arity.
    ArityMismatch {
        /// Expected argument count.
        expected: usize,
        /// Provided argument count.
        found: usize,
    },
    /// Attempted to invoke a non-callable value.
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
            Self::DivisionByZero => write!(f, "division by zero"),
            Self::InvalidShift(n) => write!(f, "shift count out of range (0..64): {n}"),
            Self::InvalidHeapRef(r) => write!(f, "invalid heap reference {}", r.0),
            Self::MissingBinding(name) => write!(f, "unbound name `{name}`"),
            Self::MissingField(field) => write!(f, "missing member or slot `{field}`"),
            Self::ArityMismatch { expected, found } => {
                write!(f, "expected {expected} arguments, got {found}")
            }
            Self::NotCallable => write!(f, "attempted to call non-callable value"),
            Self::InvalidJumpTarget(ip) => write!(f, "invalid jump target ip={ip}"),
        }
    }
}

impl std::error::Error for VmError {}

/// Bytecode virtual machine executing Koma chunks over a mark-and-sweep GC heap.
pub struct KomaVm {
    /// Garbage-collected object heap.
    pub heap: GcHeap,
    /// Operand stack.
    pub stack: Vec<Value>,
    /// Call frame stack.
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
    /// Creates a new [`KomaVm`].
    pub fn new() -> Self {
        Self {
            heap: GcHeap::default(),
            stack: Vec::with_capacity(256),
            frames: Vec::with_capacity(64),
            globals: BTreeMap::new(),
            locals: Vec::with_capacity(256),
        }
    }

    /// Allocates a mutable [`UpvalueObj`] cell on the heap and returns its [`GcRef`].
    pub fn alloc_upvalue(&mut self, initial: Value) -> GcRef {
        self.heap.alloc(HeapObject::Upvalue(UpvalueObj { value: initial }))
    }

    /// Reads the current [`Value`] stored in an upvalue cell.
    pub fn read_upvalue(&self, upvalue_ref: GcRef) -> Result<Value, VmError> {
        match self
            .heap
            .get(upvalue_ref)
            .ok_or(VmError::InvalidHeapRef(upvalue_ref))?
        {
            HeapObject::Upvalue(uv) => Ok(uv.value),
            _ => Err(VmError::TypeMismatch("expected Upvalue object")),
        }
    }

    /// Writes a new [`Value`] into an existing upvalue cell.
    pub fn write_upvalue(&mut self, upvalue_ref: GcRef, val: Value) -> Result<(), VmError> {
        match self
            .heap
            .get_mut(upvalue_ref)
            .ok_or(VmError::InvalidHeapRef(upvalue_ref))?
        {
            HeapObject::Upvalue(uv) => {
                uv.value = val;
                Ok(())
            }
            _ => Err(VmError::TypeMismatch("expected Upvalue object")),
        }
    }

    /// Executes an entry [`Chunk`] and returns its resulting [`Value`].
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

            let (raw_op, code_len) = {
                let obj = self
                    .heap
                    .get(function_ref)
                    .ok_or(VmError::InvalidHeapRef(function_ref))?;
                match obj {
                    HeapObject::Function(f) => {
                        let byte = *f
                            .function
                            .chunk
                            .code
                            .get(ip)
                            .ok_or(VmError::UnexpectedEndOfBytecode)?;
                        (byte, f.function.chunk.code.len())
                    }
                    _ => return Err(VmError::NotCallable),
                }
            };

            let op = Opcode::from_u8(raw_op).ok_or(VmError::InvalidOpcode(raw_op))?;
            self.frames[frame_idx].ip = ip + 1;

            match op {
                Opcode::Const => {
                    let idx = self.read_u16_from_frame(frame_idx)?;
                    let constant = self.get_constant_from_fn(function_ref, idx)?;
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
                    let name = self.get_string_constant_from_fn(function_ref, name_idx)?;
                    let val = self.pop()?;
                    self.globals.insert(name, val);
                    self.stack.push(Value::Unit);
                }
                Opcode::LoadGlobal => {
                    let name_idx = self.read_u16_from_frame(frame_idx)?;
                    let name = self.get_string_constant_from_fn(function_ref, name_idx)?;
                    let val = self
                        .globals
                        .get(&name)
                        .copied()
                        .ok_or_else(|| VmError::MissingBinding(name.clone()))?;
                    self.stack.push(val);
                }
                Opcode::LoadField => {
                    let field_idx = self.read_u16_from_frame(frame_idx)?;
                    let field = self.get_string_constant_from_fn(function_ref, field_idx)?;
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
                    let field = self.get_string_constant_from_fn(function_ref, field_idx)?;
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
                            if !inst.fields.contains_key(&field) {
                                return Err(VmError::MissingField(field));
                            }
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
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x.wrapping_add(y)),
                        (Value::Float(x), Value::Float(y)) => Value::Float(x + y),
                        (Value::Obj(ra), Value::Obj(rb)) => {
                            let sa = self.extract_str_from_ref(ra)?;
                            let sb = self.extract_str_from_ref(rb)?;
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
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x.wrapping_sub(y)),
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
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x.wrapping_mul(y)),
                        (Value::Float(x), Value::Float(y)) => Value::Float(x * y),
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `*`")),
                    };
                    self.stack.push(out);
                }
                Opcode::Div => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Uint(x), Value::Uint(y)) => {
                            if y == 0 {
                                return Err(VmError::DivisionByZero);
                            }
                            Value::Uint(x / y)
                        }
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
                        (Value::Uint(x), Value::Uint(y)) => x == y,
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
                        (Value::Uint(x), Value::Uint(y)) => x < y,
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
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x & y),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x & y),
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `&`")),
                    };
                    self.stack.push(out);
                }
                Opcode::BitOr => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x | y),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x | y),
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `|`")),
                    };
                    self.stack.push(out);
                }
                Opcode::BitXor => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => Value::Int(x ^ y),
                        (Value::Uint(x), Value::Uint(y)) => Value::Uint(x ^ y),
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `^`")),
                    };
                    self.stack.push(out);
                }
                Opcode::BitNot => {
                    let a = self.pop()?;
                    let out = match a {
                        Value::Int(x) => Value::Int(!x),
                        Value::Uint(x) => Value::Uint(!x),
                        _ => return Err(VmError::TypeMismatch("incompatible operand for `~`")),
                    };
                    self.stack.push(out);
                }
                Opcode::Shl => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => {
                            let shift = u32::try_from(y)
                                .ok()
                                .filter(|&s| s < 64)
                                .ok_or(VmError::InvalidShift(y as i128))?;
                            let res: i64 = x.checked_shl(shift).ok_or(VmError::InvalidShift(y as i128))?;
                            Value::Int(res)
                        }
                        (Value::Uint(x), Value::Uint(y)) => {
                            let shift = u32::try_from(y)
                                .ok()
                                .filter(|&s| s < 64)
                                .ok_or(VmError::InvalidShift(y as i128))?;
                            let res: u64 = x.checked_shl(shift).ok_or(VmError::InvalidShift(y as i128))?;
                            Value::Uint(res)
                        }                       
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `<<`")),
                    };
                    self.stack.push(out);                    
                }
                Opcode::Shr => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let out = match (a, b) {
                        (Value::Int(x), Value::Int(y)) => {
                            let shift = u32::try_from(y)
                                .ok()
                                .filter(|&s| s < 64)
                                .ok_or(VmError::InvalidShift(y as i128))?;
                            let res: i64 = x.checked_shr(shift).ok_or(VmError::InvalidShift(y as i128))?;
                            Value::Int(res)
                        }
                        (Value::Uint(x), Value::Uint(y)) => {
                            let shift = u32::try_from(y)
                                .ok()
                                .filter(|&s| s < 64)
                                .ok_or(VmError::InvalidShift(y as i128))?;
                            let res: u64 = x.checked_shr(shift).ok_or(VmError::InvalidShift(y as i128))?;
                            Value::Uint(res)
                        }                       
                        _ => return Err(VmError::TypeMismatch("incompatible operands for `>>`")),
                    };
                    self.stack.push(out);    
                }
                Opcode::MakeFunction => {
                    let proto_idx = self.read_u16_from_frame(frame_idx)?;
                    let fn_const = match self.get_constant_from_fn(function_ref, proto_idx)? {
                        ConstValue::Function(f) => f,
                        _ => return Err(VmError::TypeMismatch("expected Function constant")),
                    };
                    let fn_ref = self.heap.alloc(HeapObject::Function(FunctionObj {
                        name: fn_const.chunk.name.clone(),
                        function: fn_const,
                    }));
                    self.stack.push(Value::Obj(fn_ref));
                }
                Opcode::MakeClosure => {
                    let upvalue_count = self.read_u16_from_frame(frame_idx)? as usize;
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
                        if fields.insert(key.clone(), val).is_some() {
                            return Err(VmError::TypeMismatch("duplicate instance field"));
                        }
                    }
                    let struct_val = self.pop()?;
                    let struct_ref = struct_val
                        .as_gc_ref()
                        .ok_or(VmError::TypeMismatch("expected Struct schema GcRef"))?;

                    let schema_keys: Vec<String> = match self.heap.get(struct_ref) {
                        Some(HeapObject::Struct(s)) => s.fields.keys().cloned().collect(),
                        _ => {
                            return Err(VmError::TypeMismatch(
                                "MakeInstance requires a Struct object",
                            ))
                        }
                    };

                    if fields.len() != schema_keys.len() {
                        return Err(VmError::MissingField(format!(
                            "expected {} fields, got {}",
                            schema_keys.len(),
                            fields.len()
                        )));
                    }
                    for expected_key in schema_keys {
                        if !fields.contains_key(&expected_key) {
                            return Err(VmError::MissingField(expected_key));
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

                    let has_variant = match self.heap.get(enum_type_ref) {
                        Some(HeapObject::Enum(e)) => e.variants.contains_key(&tag),
                        _ => {
                            return Err(VmError::TypeMismatch(
                                "MakeVariant requires an Enum object",
                            ))
                        }
                    };
                    if !has_variant {
                        return Err(VmError::MissingField(format!("variant `{tag}`")));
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
                    let field = self.get_string_constant_from_fn(function_ref, field_idx)?;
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
                Opcode::LoadCapture => {
                    let capture_idx = self.read_u16_from_frame(frame_idx)? as usize;
                    let callee_ref = self.frames[frame_idx].callee_ref;
                    let upvalue_ref = match self
                        .heap
                        .get(callee_ref)
                        .ok_or(VmError::InvalidHeapRef(callee_ref))?
                    {
                        HeapObject::Closure(c) => *c
                            .upvalues
                            .get(capture_idx)
                            .ok_or_else(|| VmError::MissingField(format!("upvalue[{capture_idx}]")))?,
                        _ => return Err(VmError::TypeMismatch("LoadCapture requires a Closure")),
                    };
                    let val = self.read_upvalue(upvalue_ref)?;
                    self.stack.push(val);
                }
                Opcode::StoreCapture => {
                    let capture_idx = self.read_u16_from_frame(frame_idx)? as usize;
                    let new_val = self.pop()?;
                    let callee_ref = self.frames[frame_idx].callee_ref;
                    let upvalue_ref = match self
                        .heap
                        .get(callee_ref)
                        .ok_or(VmError::InvalidHeapRef(callee_ref))?
                    {
                        HeapObject::Closure(c) => *c
                            .upvalues
                            .get(capture_idx)
                            .ok_or_else(|| VmError::MissingField(format!("upvalue[{capture_idx}]")))?,
                        _ => return Err(VmError::TypeMismatch("StoreCapture requires a Closure")),
                    };
                    self.write_upvalue(upvalue_ref, new_val)?;
                    self.stack.push(Value::Unit);
                }
                Opcode::TypeOf => {
                    let top_val = *self.stack.last().ok_or(VmError::StackUnderflow)?;
                    let ty = self.infer_type(top_val)?;
                    let type_ref = self.heap.alloc(HeapObject::Type(ty));
                    self.stack.push(Value::Obj(type_ref));
                }
                Opcode::Jump => {
                    let target = self.read_u16_from_frame(frame_idx)? as usize;
                    if target > code_len {
                        return Err(VmError::InvalidJumpTarget(target));
                    }
                    self.frames[frame_idx].ip = target;
                }
                Opcode::JumpIfFalse => {
                    let target = self.read_u16_from_frame(frame_idx)? as usize;
                    let cond = self.pop()?;
                    match cond {
                        Value::Bool(false) => {
                            if target > code_len {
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
                    let expected_tag = self.get_string_constant_from_fn(function_ref, tag_idx)?;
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

                    let (target_fn_ref, arity) = match self.heap.get(callee_ref) {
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
                        function_ref: target_fn_ref,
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
            ConstValue::Uint(u) => Value::Uint(u),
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
            Value::Uint(_) => Ok(Type::Uint),
            Value::Float(_) => Ok(Type::Float),
            Value::Bool(_) => Ok(Type::Bool),
            Value::Unit => Ok(Type::Unit),
            Value::Obj(r) => match self.heap.get(r).ok_or(VmError::InvalidHeapRef(r))? {
                HeapObject::Str(_) => Ok(Type::Str),
                HeapObject::Function(f) => Ok(Type::Callable(f.function.signature.clone())),
                HeapObject::Upvalue(uv) => self.infer_type(uv.value),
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
        self.extract_str_from_ref(gc_ref)
    }

    fn extract_str_from_ref(&self, gc_ref: GcRef) -> Result<String, VmError> {
        match self.heap.get(gc_ref) {
            Some(HeapObject::Str(s)) => Ok(s.clone()),
            _ => Err(VmError::TypeMismatch("expected string object")),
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

    fn get_constant_from_fn(&self, function_ref: GcRef, idx: u16) -> Result<ConstValue, VmError> {
        match self.heap.get(function_ref) {
            Some(HeapObject::Function(f)) => f
                .function
                .chunk
                .constants
                .get(idx as usize)
                .cloned()
                .ok_or_else(|| VmError::MissingBinding(format!("const#{idx}"))),
            _ => Err(VmError::NotCallable),
        }
    }

    fn get_string_constant_from_fn(
        &self,
        function_ref: GcRef,
        idx: u16,
    ) -> Result<String, VmError> {
        match self.get_constant_from_fn(function_ref, idx)? {
            ConstValue::Str(s) => Ok(s),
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