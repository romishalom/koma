//! Bytecode related items for the Koma virtual machine

use std::collections::BTreeMap;

use crate::runtime::{CallableType, ConstValue, EnumType, Module, Function, StructType, Type};

/// Virtual machine instruction opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Opcode {
    /// Push a materialized constant from the constant pool: `Const(u16)`.
    Const = 0x01,
    /// Discard the top value on the operand stack.
    Pop = 0x02,
    /// Duplicate the top value on the operand stack.
    Dup = 0x03,

    /// Bind (`:=`) the top stack value into a local slot: `StoreLocal(u16)`.
    StoreLocal = 0x10,
    /// Push the value from a local slot onto the stack: `LoadLocal(u16)`.
    LoadLocal = 0x11,
    /// Bind (`:=`) the top stack value into a global/module binding: `StoreGlobal(u16)`.
    StoreGlobal = 0x12,
    /// Push a global/module binding value onto the stack: `LoadGlobal(u16)`.
    LoadGlobal = 0x13,
    /// Read a named field or binding from an instance or module: `LoadField(u16)`.
    LoadField = 0x14,
    /// Write a named field on a runtime instance: `StoreField(u16)`.
    StoreField = 0x15,

    /// Add two `Int` values, two `Uint` values, two `Float` values, or concatenate two `Str` values.
    Add = 0x20,
    /// Subtract two `Int`, two `Uint` values, or two `Float` values.
    Sub = 0x21,
    /// Multiply two `Int`, two `Uint` values, or two `Float` values.
    Mul = 0x22,
    /// Divide two `Int`, two `Uint`, or two `Float` values.
    Div = 0x23,
    /// Compare two values for equality and push a `Bool`.
    Eq = 0x24,
    /// Compare two `Int`, `Uint`, or `Float` values (`a < b`) and push a `Bool`.
    Lt = 0x25,
    /// Logical negation on a `Bool` value.
    Not = 0x26,

    /// Bitwise AND on two `Int` or two `Uint` values.
    BitAnd = 0x28,
    /// Bitwise OR on two `Int` or two `Uint` values.
    BitOr = 0x29,
    /// Bitwise XOR on two `Int` or two `Uint` values.
    BitXor = 0x2A,
    /// Bitwise NOT on an `Int` or `Uint` value.
    BitNot = 0x2B,
    /// Bitwise shift left on an `Int` or `Uint` value: `Shl`.
    Shl = 0x2C,
    /// Bitwise arithmetic/logical shift right on an `Int` or `Uint` value: `Shr`.
    Shr = 0x2D,

    /// Instantiate a standalone function object from a constant `Function`: `MakeFunction(u16)`.
    MakeFunction = 0x30,
    /// Instantiate a closure object wrapping a function and captured values: `MakeClosure(u16)`.
    MakeClosure = 0x31,
    /// Instantiate a first-class struct schema object: `MakeStruct(u16)`.
    MakeStruct = 0x32,
    /// Instantiate a first-class enum schema object: `MakeEnum(u16)`.
    MakeEnum = 0x33,
    /// Instantiate a runtime struct instance from a struct schema: `MakeInstance(u16)`.
    MakeInstance = 0x34,
    /// Instantiate a runtime variant object from an enum schema: `MakeVariant(u16)`.
    MakeVariant = 0x35,
    /// Instantiate a first-class module object: `MakeModule(u16)`.
    MakeModule = 0x36,
    /// Extract a named payload field from a variant object: `GetVariantField(u16)`.
    GetVariantField = 0x37,
    /// Inspect the top stack value and push its `Type` value onto the stack.
    TypeOf = 0x38,
    /// Read the value stored in upvalue cell `idx` of the active closure: `LoadCapture(u16)`.
    LoadCapture = 0x39,
    /// Update (`:=`) the value stored in upvalue cell `idx` of the active closure: `StoreCapture(u16)`.
    StoreCapture = 0x3A,

    /// Unconditional jump to bytecode offset: `Jump(u16)`.
    Jump = 0x40,
    /// Pop a `Bool` and jump to bytecode offset if `false`: `JumpIfFalse(u16)`.
    JumpIfFalse = 0x41,
    /// Check whether the top stack variant has a given tag and push a `Bool`: `MatchTag(u16)`.
    MatchTag = 0x42,

    /// Invoke a function or closure with `N` arguments: `Call(u16)`.
    Call = 0x50,
    /// Return the top stack value from the current call frame.
    Return = 0x51,

    /// Stop execution and return the top value (or `Unit` if empty).
    Halt = 0xFF,
}

impl Opcode {
    /// Decodes a raw byte into an [`Opcode`], returning `None` for unrecognized bytes.
    pub fn from_u8(byte: u8) -> Option<Self> {
        match byte {
            0x01 => Some(Self::Const),
            0x02 => Some(Self::Pop),
            0x03 => Some(Self::Dup),
            0x10 => Some(Self::StoreLocal),
            0x11 => Some(Self::LoadLocal),
            0x12 => Some(Self::StoreGlobal),
            0x13 => Some(Self::LoadGlobal),
            0x14 => Some(Self::LoadField),
            0x15 => Some(Self::StoreField),
            0x20 => Some(Self::Add),
            0x21 => Some(Self::Sub),
            0x22 => Some(Self::Mul),
            0x23 => Some(Self::Div),
            0x24 => Some(Self::Eq),
            0x25 => Some(Self::Lt),
            0x26 => Some(Self::Not),
            0x28 => Some(Self::BitAnd),
            0x29 => Some(Self::BitOr),
            0x2A => Some(Self::BitXor),
            0x2B => Some(Self::BitNot),
            0x2C => Some(Self::Shl),
            0x2D => Some(Self::Shr),
            0x30 => Some(Self::MakeFunction),
            0x31 => Some(Self::MakeClosure),
            0x32 => Some(Self::MakeStruct),
            0x33 => Some(Self::MakeEnum),
            0x34 => Some(Self::MakeInstance),
            0x35 => Some(Self::MakeVariant),
            0x36 => Some(Self::MakeModule),
            0x37 => Some(Self::GetVariantField),
            0x38 => Some(Self::TypeOf),
            0x39 => Some(Self::LoadCapture),
            0x3A => Some(Self::StoreCapture),
            0x40 => Some(Self::Jump),
            0x41 => Some(Self::JumpIfFalse),
            0x42 => Some(Self::MatchTag),
            0x50 => Some(Self::Call),
            0x51 => Some(Self::Return),
            0xFF => Some(Self::Halt),
            _ => None,
        }
    }
}

/// Magic header identifying Koma `.kbc` bytecode files (`KOMA`).
pub const MAGIC: &[u8; 4] = b"KOMA";
/// Binary `.kbc` format version.
pub const VERSION: u16 = 1;

/// Nameless compiled bytecode sequence, constant pool, and source line table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chunk {
    /// Raw instruction bytes and operands.
    pub code: Vec<u8>,
    /// Constant pool entries.
    pub constants: Vec<ConstValue>,
    /// Source line number for each byte in `code`.
    pub lines: Vec<usize>,
}

impl Chunk {
    /// Creates an empty nameless [`Chunk`].
    pub fn new() -> Self {
        Self {
            code: Vec::new(),
            constants: Vec::new(),
            lines: Vec::new(),
        }
    }

    /// Writes a single byte and line number to the chunk.
    pub fn write_u8(&mut self, byte: u8, line: usize) {
        self.code.push(byte);
        self.lines.push(line);
    }

    /// Writes a big-endian `u16` operand across two bytes.
    pub fn write_u16(&mut self, value: u16, line: usize) {
        let bytes = value.to_be_bytes();
        self.write_u8(bytes[0], line);
        self.write_u8(bytes[1], line);
    }

    /// Appends a [`ConstValue`] and returns its `u16` constant pool index.
    pub fn add_constant(&mut self, value: ConstValue) -> Result<u16, String> {
        let idx = u16::try_from(self.constants.len())
            .map_err(|_| "constant pool overflow (exceeds u16::MAX)".to_string())?;
        self.constants.push(value);
        Ok(idx)
    }

    /// Reads a big-endian `u16` at `offset` if two bytes remain.
    pub fn read_u16(&self, offset: usize) -> Option<u16> {
        let b0 = *self.code.get(offset)?;
        let b1 = *self.code.get(offset + 1)?;
        Some(u16::from_be_bytes([b0, b1]))
    }

    /// Encodes the chunk into `.kbc` binary bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(64 + self.code.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_be_bytes());

        let code_len =
            u32::try_from(self.code.len()).map_err(|_| "bytecode too large".to_string())?;
        out.extend_from_slice(&code_len.to_be_bytes());
        out.extend_from_slice(&self.code);

        let lines_len =
            u32::try_from(self.lines.len()).map_err(|_| "line table too large".to_string())?;
        out.extend_from_slice(&lines_len.to_be_bytes());
        for &line in &self.lines {
            let l = u32::try_from(line).map_err(|_| "line number overflow".to_string())?;
            out.extend_from_slice(&l.to_be_bytes());
        }

        let const_len = u32::try_from(self.constants.len())
            .map_err(|_| "constant pool too large".to_string())?;
        out.extend_from_slice(&const_len.to_be_bytes());
        for c in &self.constants {
            write_const(&mut out, c)?;
        }

        Ok(out)
    }

    /// Decodes a [`Chunk`] from `.kbc` binary bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut cursor = 0usize;
        if bytes.len() < 6 || &bytes[0..4] != MAGIC {
            return Err("invalid Koma bytecode magic header (expected KOMA)".to_string());
        }
        cursor += 4;
        let ver = read_u16_be(bytes, &mut cursor)?;
        if ver != VERSION {
            return Err(format!("unsupported .kbc bytecode version {ver}"));
        }

        let code_len = read_u32_be(bytes, &mut cursor)? as usize;
        if cursor + code_len > bytes.len() {
            return Err("truncated bytecode stream".to_string());
        }
        let code = bytes[cursor..cursor + code_len].to_vec();
        cursor += code_len;

        let lines_len = read_u32_be(bytes, &mut cursor)? as usize;
        let mut lines = Vec::with_capacity(lines_len);
        for _ in 0..lines_len {
            lines.push(read_u32_be(bytes, &mut cursor)? as usize);
        }

        let const_len = read_u32_be(bytes, &mut cursor)? as usize;
        let mut constants = Vec::with_capacity(const_len);
        for _ in 0..const_len {
            constants.push(read_const(bytes, &mut cursor)?);
        }

        Ok(Self {
            code,
            constants,
            lines,
        })
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) -> Result<(), String> {
    let len = u32::try_from(s.len()).map_err(|_| "string too long".to_string())?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

fn read_str(bytes: &[u8], cursor: &mut usize) -> Result<String, String> {
    let len = read_u32_be(bytes, cursor)? as usize;
    if *cursor + len > bytes.len() {
        return Err("truncated string in bytecode".to_string());
    }
    let slice = &bytes[*cursor..*cursor + len];
    *cursor += len;
    String::from_utf8(slice.to_vec()).map_err(|e| format!("invalid UTF-8 in bytecode: {e}"))
}

fn write_const(out: &mut Vec<u8>, c: &ConstValue) -> Result<(), String> {
    match c {
        ConstValue::Int(i) => {
            out.push(1);
            out.extend_from_slice(&i.to_be_bytes());
        }
        ConstValue::Uint(u) => {
            out.push(2);
            out.extend_from_slice(&u.to_be_bytes());
        }
        ConstValue::Float(f) => {
            out.push(3);
            out.extend_from_slice(&f.to_bits().to_be_bytes());
        }
        ConstValue::Bool(b) => {
            out.push(4);
            out.push(u8::from(*b));
        }
        ConstValue::Str(s) => {
            out.push(5);
            write_str(out, s)?;
        }
        ConstValue::Unit => {
            out.push(6);
        }
        ConstValue::Function(func) => {
            out.push(7);
            write_function(out, func)?;
        }
        ConstValue::Module(m) => {
            out.push(8);
            write_module(out, m)?;
        }
        ConstValue::Type(ty) => {
            out.push(9);
            write_type(out, ty)?;
        }
    }
    Ok(())
}

fn read_const(bytes: &[u8], cursor: &mut usize) -> Result<ConstValue, String> {
    let tag = *bytes.get(*cursor).ok_or("unexpected EOF in constant")?;
    *cursor += 1;
    match tag {
        1 => Ok(ConstValue::Int(read_i64_be(bytes, cursor)?)),
        2 => Ok(ConstValue::Uint(read_u64_be(bytes, cursor)?)),
        3 => Ok(ConstValue::Float(f64::from_bits(read_u64_be(
            bytes, cursor,
        )?))),
        4 => {
            let b = *bytes.get(*cursor).ok_or("unexpected EOF in bool")?;
            *cursor += 1;
            Ok(ConstValue::Bool(b != 0))
        }
        5 => Ok(ConstValue::Str(read_str(bytes, cursor)?)),
        6 => Ok(ConstValue::Unit),
        7 => Ok(ConstValue::Function(read_function(bytes, cursor)?)),
        8 => Ok(ConstValue::Module(read_module(bytes, cursor)?)),
        9 => Ok(ConstValue::Type(read_type(bytes, cursor)?)),
        _ => Err(format!("unknown constant tag {tag}")),
    }
}

fn write_function(out: &mut Vec<u8>, func: &Function) -> Result<(), String> {
    let arity =
        u32::try_from(func.signature.param_types.len()).map_err(|_| "arity overflow".to_string())?;
    out.extend_from_slice(&arity.to_be_bytes());
    write_callable_type(out, &func.signature)?;
    let sub = func.chunk.to_bytes()?;
    let sub_len = u32::try_from(sub.len()).map_err(|_| "sub-chunk too large".to_string())?;
    out.extend_from_slice(&sub_len.to_be_bytes());
    out.extend_from_slice(&sub);
    Ok(())
}

fn read_function(bytes: &[u8], cursor: &mut usize) -> Result<Function, String> {
    let _arity = read_u32_be(bytes, cursor)?;
    let signature = read_callable_type(bytes, cursor)?;
    let sub_len = read_u32_be(bytes, cursor)? as usize;
    if *cursor + sub_len > bytes.len() {
        return Err("truncated function chunk".to_string());
    }
    let chunk = Chunk::from_bytes(&bytes[*cursor..*cursor + sub_len])?;
    *cursor += sub_len;
    Ok(Function { signature, chunk })
}

fn write_module(out: &mut Vec<u8>, m: &Module) -> Result<(), String> {
    let count =
        u32::try_from(m.members.len()).map_err(|_| "members count overflow".to_string())?;
    out.extend_from_slice(&count.to_be_bytes());
    for (member_name, member_val) in &m.members {
        write_str(out, member_name)?;
        write_const(out, member_val)?;
    }
    Ok(())
}

fn read_module(bytes: &[u8], cursor: &mut usize) -> Result<Module, String> {
    let count = read_u32_be(bytes, cursor)? as usize;
    let mut members = BTreeMap::new();
    for _ in 0..count {
        let member_name = read_str(bytes, cursor)?;
        let member_val = read_const(bytes, cursor)?;
        members.insert(member_name, member_val);
    }
    Ok(Module { members })
}

fn write_callable_type(out: &mut Vec<u8>, sig: &CallableType) -> Result<(), String> {
    let arity =
        u32::try_from(sig.param_types.len()).map_err(|_| "callable arity overflow".to_string())?;
    out.extend_from_slice(&arity.to_be_bytes());
    let param_len =
        u32::try_from(sig.param_types.len()).map_err(|_| "params length overflow".to_string())?;
    out.extend_from_slice(&param_len.to_be_bytes());
    for p in &sig.param_types {
        write_type(out, p)?;
    }
    write_type(out, &sig.return_type)?;
    Ok(())
}

fn read_callable_type(bytes: &[u8], cursor: &mut usize) -> Result<CallableType, String> {
    let _arity = read_u32_be(bytes, cursor)?;
    let param_len = read_u32_be(bytes, cursor)? as usize;
    let mut param_types = Vec::with_capacity(param_len);
    for _ in 0..param_len {
        param_types.push(read_type(bytes, cursor)?);
    }
    let return_type = Box::new(read_type(bytes, cursor)?);
    Ok(CallableType {
        param_types,
        return_type,
    })
}

fn write_struct_type(out: &mut Vec<u8>, st: &StructType) -> Result<(), String> {
    let count =
        u32::try_from(st.fields.len()).map_err(|_| "fields count overflow".to_string())?;
    out.extend_from_slice(&count.to_be_bytes());
    for (field_name, field_ty) in &st.fields {
        write_str(out, field_name)?;
        write_type(out, field_ty)?;
    }
    Ok(())
}

fn read_struct_type(bytes: &[u8], cursor: &mut usize) -> Result<StructType, String> {
    let count = read_u32_be(bytes, cursor)? as usize;
    let mut fields = BTreeMap::new();
    for _ in 0..count {
        let field_name = read_str(bytes, cursor)?;
        let field_ty = read_type(bytes, cursor)?;
        fields.insert(field_name, field_ty);
    }
    Ok(StructType { fields })
}

fn write_enum_type(out: &mut Vec<u8>, et: &EnumType) -> Result<(), String> {
    let count =
        u32::try_from(et.variants.len()).map_err(|_| "variants count overflow".to_string())?;
    out.extend_from_slice(&count.to_be_bytes());
    for (variant_name, variant_struct) in &et.variants {
        write_str(out, variant_name)?;
        write_struct_type(out, variant_struct)?;
    }
    Ok(())
}

fn read_enum_type(bytes: &[u8], cursor: &mut usize) -> Result<EnumType, String> {
    let count = read_u32_be(bytes, cursor)? as usize;
    let mut variants = BTreeMap::new();
    for _ in 0..count {
        let variant_name = read_str(bytes, cursor)?;
        let variant_struct = read_struct_type(bytes, cursor)?;
        variants.insert(variant_name, variant_struct);
    }
    Ok(EnumType { variants })
}

fn write_type(out: &mut Vec<u8>, ty: &Type) -> Result<(), String> {
    match ty {
        Type::Int => out.push(1),
        Type::Uint => out.push(2),
        Type::Float => out.push(3),
        Type::Bool => out.push(4),
        Type::Str => out.push(5),
        Type::Unit => out.push(6),
        Type::Callable(sig) => {
            out.push(7);
            write_callable_type(out, sig)?;
        }
        Type::Struct(st) => {
            out.push(8);
            write_struct_type(out, st)?;
        }
        Type::Enum(et) => {
            out.push(9);
            write_enum_type(out, et)?;
        }
        Type::Module => out.push(10),
        Type::Type => out.push(11),
    }
    Ok(())
}

fn read_type(bytes: &[u8], cursor: &mut usize) -> Result<Type, String> {
    let tag = *bytes.get(*cursor).ok_or("unexpected EOF in type tag")?;
    *cursor += 1;
    match tag {
        1 => Ok(Type::Int),
        2 => Ok(Type::Uint),
        3 => Ok(Type::Float),
        4 => Ok(Type::Bool),
        5 => Ok(Type::Str),
        6 => Ok(Type::Unit),
        7 => Ok(Type::Callable(read_callable_type(bytes, cursor)?)),
        8 => Ok(Type::Struct(read_struct_type(bytes, cursor)?)),
        9 => Ok(Type::Enum(read_enum_type(bytes, cursor)?)),
        10 => Ok(Type::Module),
        11 => Ok(Type::Type),
        _ => Err(format!("unknown type tag {tag}")),
    }
}

fn read_u16_be(bytes: &[u8], cursor: &mut usize) -> Result<u16, String> {
    if *cursor + 2 > bytes.len() {
        return Err("unexpected EOF reading u16".to_string());
    }
    let val = u16::from_be_bytes([bytes[*cursor], bytes[*cursor + 1]]);
    *cursor += 2;
    Ok(val)
}

fn read_u32_be(bytes: &[u8], cursor: &mut usize) -> Result<u32, String> {
    if *cursor + 4 > bytes.len() {
        return Err("unexpected EOF reading u32".to_string());
    }
    let val = u32::from_be_bytes([
        bytes[*cursor],
        bytes[*cursor + 1],
        bytes[*cursor + 2],
        bytes[*cursor + 3],
    ]);
    *cursor += 4;
    Ok(val)
}

fn read_u64_be(bytes: &[u8], cursor: &mut usize) -> Result<u64, String> {
    if *cursor + 8 > bytes.len() {
        return Err("unexpected EOF reading u64".to_string());
    }
    let val = u64::from_be_bytes([
        bytes[*cursor],
        bytes[*cursor + 1],
        bytes[*cursor + 2],
        bytes[*cursor + 3],
        bytes[*cursor + 4],
        bytes[*cursor + 5],
        bytes[*cursor + 6],
        bytes[*cursor + 7],
    ]);
    *cursor += 8;
    Ok(val)
}

fn read_i64_be(bytes: &[u8], cursor: &mut usize) -> Result<i64, String> {
    Ok(read_u64_be(bytes, cursor)? as i64)
}