// src/runtime/value.rs
//! Runtime values, first-class types, and garbage-collected heap objects in Koma.

use std::collections::BTreeMap;

use crate::bytecode::Chunk;
use crate::memory::GcRef;

/// Compile-time constant value stored in a [`Chunk`]'s constant pool.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstValue {
    /// Signed 64-bit integer literal.
    Int(i64),
    /// Unsigned 64-bit integer literal.
    Uint(u64),
    /// 64-bit floating-point literal.
    Float(f64),
    /// Boolean literal.
    Bool(bool),
    /// UTF-8 string literal.
    Str(String),
    /// Unit value literal.
    Unit,
    /// Nameless function prototype constant.
    Function(Function),
    /// Module constant.
    Module(Module),
    /// First-class type constant.
    Type(Type),
}
/// Compiled function definition holding signature and bytecode chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// Callable type signature.
    pub signature: CallableType,
    /// Bytecode instructions and constants for this function.
    pub chunk: Chunk,
}

impl Function {
    /// Number of parameters expected by this function.
    pub fn arity(&self) -> usize {
        self.signature.param_types.len()
    }
}

/// Module constant representation in Koma.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    /// Mapping from module member name to its [`ConstValue`].
    pub members: BTreeMap<String, ConstValue>,
}

/// First-class type representation in Koma.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    /// Signed 64-bit integer type.
    Int,
    /// Unsigned 64-bit integer type.
    Uint,
    /// 64-bit floating-point type.
    Float,
    /// Boolean type.
    Bool,
    /// UTF-8 string type.
    Str,
    /// Unit type.
    Unit,
    /// Function or closure type signature.
    Callable(CallableType),
    /// Struct type definition.
    Struct(StructType),
    /// Enum / sum type definition.
    Enum(EnumType),
    /// Module type.
    Module,
    /// Meta-type of a first-class [`Type`] value.
    Type,
}

/// Field schema for a struct or variant payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructType {
    /// Mapping from field name to field [`Type`].
    pub fields: BTreeMap<String, Type>,
}

/// Signature of a callable function or closure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallableType {
    /// Ordered parameter types.
    pub param_types: Vec<Type>,
    /// Return type.
    pub return_type: Box<Type>,
}

/// Variant map for an enum type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumType {
    /// Mapping from variant tag name to its field schema.
    pub variants: BTreeMap<String, StructType>,
}

/// Stack and binding value in Koma (no `null`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    /// 64-bit integer value.
    Int(i64),
    /// Unsigned 64-bit integer value.
    Uint(u64),
    /// 64-bit floating-point value.
    Float(f64),
    /// Boolean value.
    Bool(bool),
    /// Unit value.
    Unit,
    /// Reference to a garbage-collected [`HeapObject`].
    Obj(GcRef),
}

impl Value {
    /// Extracts the underlying [`GcRef`] if this [`Value`] is a heap object reference.
    pub fn as_gc_ref(self) -> Option<GcRef> {
        match self {
            Value::Obj(r) => Some(r),
            _ => None,
        }
    }
}

/// Standalone function value with no captured environment.
#[derive(Debug, Clone)]
pub struct FunctionObj {
    /// Underlying compiled [`Function`].
    pub function: Function,
}

/// Heap-allocated mutable cell shared by one or more closures capturing a variable.
#[derive(Debug, Clone)]
pub struct UpvalueObj {
    /// Current bound [`Value`] held by this upvalue cell.
    pub value: Value,
}

/// Closure value wrapping a [`FunctionObj`] `GcRef` and shared mutable [`UpvalueObj`] `GcRef`s.
#[derive(Debug, Clone)]
pub struct ClosureObj {
    /// Reference to the underlying [`FunctionObj`] on the heap.
    pub function_ref: GcRef,
    /// References to heap-allocated [`UpvalueObj`] cells.
    pub upvalues: Vec<GcRef>,
}

/// Struct type/schema object created by `Opcode::MakeStruct`.
#[derive(Debug, Clone)]
pub struct StructObj {
    /// Mapping from field name to a heap [`GcRef`].
    pub fields: BTreeMap<String, GcRef>,
}

/// Enum type/schema object created by `Opcode::MakeEnum`.
#[derive(Debug, Clone)]
pub struct EnumObj {
    /// Mapping from variant tag name to a heap [`GcRef`].
    pub variants: BTreeMap<String, GcRef>,
}

/// Runtime data instance created by `Opcode::MakeInstance`.
#[derive(Debug, Clone)]
pub struct InstanceObj {
    /// Reference to the [`StructObj`] schema on the heap.
    pub struct_ref: GcRef,
    /// Field values keyed by field name.
    pub fields: BTreeMap<String, Value>,
}

/// Runtime enum variant value created by `Opcode::MakeVariant`.
#[derive(Debug, Clone)]
pub struct VariantObj {
    /// Reference to the [`EnumObj`] schema on the heap.
    pub enum_type_ref: GcRef,
    /// Variant tag name.
    pub tag: String,
    /// Named payload values for this variant.
    pub payload: BTreeMap<String, Value>,
}

/// First-class module value containing bindings created with `:=`.
#[derive(Debug, Clone)]
pub struct ModuleObj {
    /// Exported/bound values inside the module.
    pub members: BTreeMap<String, Value>,
}

/// All heap-allocated objects managed by Koma's garbage collector.
#[derive(Debug, Clone)]
pub enum HeapObject {
    /// Heap-allocated string.
    Str(String),
    /// Standalone function object.
    Function(FunctionObj),
    /// Shared mutable upvalue cell.
    Upvalue(UpvalueObj),
    /// Closure object referencing a function and upvalue cells.
    Closure(ClosureObj),
    /// Struct schema object.
    Struct(StructObj),
    /// Enum schema object.
    Enum(EnumObj),
    /// Runtime struct instance object.
    Instance(InstanceObj),
    /// Runtime variant object.
    Variant(VariantObj),
    /// First-class module object.
    Module(ModuleObj),
    /// First-class [`Type`] value on the heap.
    Type(Type),
}

impl HeapObject {
    /// Appends all outgoing [`GcRef`] edges from this heap object into `roots`.
    pub fn trace(&self, roots: &mut Vec<GcRef>) {
        match self {
            HeapObject::Str(_) | HeapObject::Function(_) | HeapObject::Type(_) => {}
            HeapObject::Upvalue(uv) => {
                if let Some(r) = uv.value.as_gc_ref() {
                    roots.push(r);
                }
            }
            HeapObject::Closure(c) => {
                roots.push(c.function_ref);
                for &uv_ref in &c.upvalues {
                    roots.push(uv_ref);
                }
            }
            HeapObject::Struct(s) => {
                for r in s.fields.values() {
                    roots.push(*r);
                }
            }
            HeapObject::Enum(e) => {
                for r in e.variants.values() {
                    roots.push(*r);
                }
            }
            HeapObject::Instance(inst) => {
                roots.push(inst.struct_ref);
                for v in inst.fields.values() {
                    if let Some(r) = v.as_gc_ref() {
                        roots.push(r);
                    }
                }
            }
            HeapObject::Variant(vr) => {
                roots.push(vr.enum_type_ref);
                for v in vr.payload.values() {
                    if let Some(r) = v.as_gc_ref() {
                        roots.push(r);
                    }
                }
            }
            HeapObject::Module(m) => {
                for v in m.members.values() {
                    if let Some(r) = v.as_gc_ref() {
                        roots.push(r);
                    }
                }
            }
        }
    }
}