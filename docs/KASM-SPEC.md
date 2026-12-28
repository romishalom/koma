# KOMA Assembly (`.kasm`) Specification

**Version:** 1.0 (Aligned with `.kbc` format version `1`, magic `"KOMA"`)

**Target VM:** Koma Virtual Machine (`bytecode.rs`)

## 1. Overview & Purpose

`.kasm` (Koma Assembly) is a human-readable textual assembly format that maps one-to-one to the Koma Virtual Machine's binary bytecode format (`.kbc`), as defined by `Chunk`, `Opcode`, and `ConstValue` in `bytecode.rs`.

A `.kasm` file is designed to:

* Represent a compiled `Chunk` (bytecode stream, constant pool, and line table) clearly and concisely without losing round-trip fidelity with `Chunk::to_bytes` and `Chunk::from_bytes`.

* Eliminate repetitive or inferable binary metadata (such as headers, byte/element counts, and duplicate arity fields) during parsing and serialization.

* Support ergonomic assembler features like symbolic jump labels that assemble cleanly into raw `u16` byte offsets without changing the VM or `.kbc` binary format.

* Serve as both a hand-writable test/inspection format and a clean disassembly/assembly target for VM tooling.

## 2. Core Design Decisions

### 2.1 One-to-One Binary Fidelity

Every binary construct in `Chunk::from_bytes` has a direct textual representation in `.kasm`:

* Top-level `Chunk` (`code`, `lines`, `constants`)

* Instruction stream (`Opcode` bytes + big-endian `u16` operands where applicable)

* Constant pool (`ConstValue` tags `1`–`9`, including nested `Function` chunks, `Module` member maps, and `Type` descriptors)

No implicit semantic transformations alter instruction meaning or constant pool ordering when round-tripping `.kbc` $\leftrightarrow$ `.kasm`.

### 2.2 Parser Inference & Redundancy Omission

Binary formats require explicit lengths, magic headers, and repeated counts to frame streams safely. In `.kasm`, redundant fields are omitted when they can be inferred or defaulted:

* **Magic & version:** `MAGIC` (`"KOMA"`) and `VERSION` (`1`) are emitted automatically by default unless overridden.

* **Collection lengths:** `code_len`, `lines_len`, `const_len`, `member_count`, `param_len`, struct field counts, and enum variant counts are derived from the parsed elements.

* **Duplicate arity:** `Function.arity` and `CallableType.arity` both equal `param_types.len()` in `bytecode.rs` and are inferred from the parameter list.

* **Operand presence:** Whether an instruction takes a `u16` operand is fixed by its `Opcode` mnemonic.

* **Line numbers:** `Chunk::lines` stores one line number per byte in `code`. In `.kasm`, instructions carry optional `@<line>` annotations that apply to every byte of that instruction and carry forward to subsequent instructions until changed.

### 2.3 Symbolic Jump Labels

To avoid manual byte-offset arithmetic and off-by-one/off-by-two jump bugs when editing instructions, `.kasm` supports symbolic labels for jump targets:

* **Assembler-only feature:** Labels are resolved into big-endian `u16` byte offsets during `.kasm` $\rightarrow$ `.kbc` assembly. `Opcode::Jump(u16)`, `Opcode::JumpIfFalse(u16)`, and the `.kbc` binary layout remain unchanged.

* **Per-chunk scope:** Label tables are scoped to a single `Chunk` (top-level `chunk { ... }` or an inner `fn (...) -> ... { ... }` block). A label in one chunk cannot be referenced from another chunk.

* **Forward and backward references:** Labels may be referenced before or after they are defined within the same chunk. Forward references record a fixup patched once the instruction stream finishes; duplicate label names in the same chunk or unresolved labels after chunk assembly are parse/assembly errors.

### 2.4 Lexical & Structural Conventions

* **Case separation:** Instruction mnemonics are written in `UPPER_SNAKE_CASE` (matching `Opcode` variants), while keywords, type names, and structural blocks use lowercase (`chunk`, `constants`, `fn`, `module`, `struct`, `enum`, `type`, `unit`, `true`, `false`).

* **Brace & bracket grouping:** `chunk { ... }` and structured constants (`fn ... { ... }`, `module { ... }`, `struct { ... }`, `enum { ... }`) use braces `{ ... }`, while ordered pools and lists (`constants [ ... ]`, parameter lists `[ ... ]`) use brackets `[ ... ]`.

* **Comments:** Line comments begin with `;` or `//` and run to the end of the line (ignored during parsing).

## 3. Top-Level `Chunk` Structure

A `.kasm` document defines a `chunk` block corresponding to a `Chunk` struct:

```
chunk {
  [magic "<4-byte-ascii>"]
  [version <u16>]

  (<label_def> | <instruction_or_raw_byte>)*

  [constants [
    <const_entry>, ...
  ]]
}

```

### Rules & Defaults

* **`magic`**: Optional. Defaults to `"KOMA"`. If specified, must be a 4-byte string matching `MAGIC`.

* **`version`**: Optional. Defaults to `1`. Must match `VERSION` (`1`) when decoded by `Chunk::from_bytes`.

* **Labels & Instructions**: Zero or more label definitions and instruction lines inside `chunk { ... }`. If omitted or empty, `code` is empty (`[]`).

* **`constants`**: Optional `[ ... ]` list of `ConstValue` entries. Entries are `0`-indexed in order of appearance (`CONST 0`, `CONST 1`, etc.). If omitted or empty, `constants` is empty (`[]`).

### Label Definitions & Resolution

* **Syntax:** `<ident>:` on its own line (or preceding an instruction), where `<ident>` is an identifier matching `[A-Za-z_][A-Za-z0-9_]*`.

* **Byte offset:** A label records the current byte length of `code` (`code.len()`) at the point it appears and emits `0` bytes into `code` or `lines`.

* **Jump operands:** `JUMP` and `JUMP_IF_FALSE` accept either a literal `u16` byte offset or a `<label>` name in the current chunk. The resolved offset must fit in `u16` (`0..=65535`).

### Line Table (`lines`) Expansion

In `Chunk`, `lines` has length equal to `code.len()`—one line number per byte:

* An instruction at byte offset `pc` with byte length `len` (`1` for operandless opcodes, `3` for `u16`-operand opcodes) occupies bytes `pc..pc + len`.

* If `@<line>` is written on an instruction (e.g., `CONST 0 @1`), the active line becomes `<line>` (a non-negative integer) and is recorded `len` times.

* If `@<line>` is omitted, the instruction inherits the previous active line (defaulting to `1` at the start of a chunk).

## 4. Instruction Set (`Opcode` Mapping)

### 4.1 Instructions with a `u16` Operand (3 Bytes: 1 Opcode Byte + Big-Endian `u16`)

Syntax: `<MNEMONIC> <u16_or_label> [@<line>]` *(label operands apply to `JUMP` and `JUMP_IF_FALSE`)*

| Mnemonic | Hex | `Opcode` Variant | Description | 
| ----- | ----- | ----- | ----- | 
| `CONST` | `0x01` | `Const(u16)` | Push materialized constant from constant pool index | 
| `STORE_LOCAL` | `0x10` | `StoreLocal(u16)` | Bind top stack value into local slot | 
| `LOAD_LOCAL` | `0x11` | `LoadLocal(u16)` | Push value from local slot onto stack | 
| `STORE_GLOBAL` | `0x12` | `StoreGlobal(u16)` | Bind top stack value into global/module slot | 
| `LOAD_GLOBAL` | `0x13` | `LoadGlobal(u16)` | Push global/module binding value onto stack | 
| `LOAD_FIELD` | `0x14` | `LoadField(u16)` | Read named field/binding index from instance or module | 
| `STORE_FIELD` | `0x15` | `StoreField(u16)` | Write field index on runtime instance | 
| `MAKE_FUNCTION` | `0x30` | `MakeFunction(u16)` | Instantiate standalone function from constant index | 
| `MAKE_CLOSURE` | `0x31` | `MakeClosure(u16)` | Instantiate closure wrapping function and captures | 
| `MAKE_STRUCT` | `0x32` | `MakeStruct(u16)` | Instantiate first-class struct schema from constant index | 
| `MAKE_ENUM` | `0x33` | `MakeEnum(u16)` | Instantiate first-class enum schema from constant index | 
| `MAKE_INSTANCE` | `0x34` | `MakeInstance(u16)` | Instantiate runtime struct instance from schema index | 
| `MAKE_VARIANT` | `0x35` | `MakeVariant(u16)` | Instantiate runtime enum variant from schema index | 
| `MAKE_MODULE` | `0x36` | `MakeModule(u16)` | Instantiate first-class module from constant index | 
| `GET_VARIANT_FIELD` | `0x37` | `GetVariantField(u16)` | Extract named payload field index from variant | 
| `LOAD_CAPTURE` | `0x39` | `LoadCapture(u16)` | Read upvalue cell index of active closure | 
| `STORE_CAPTURE` | `0x3A` | `StoreCapture(u16)` | Update upvalue cell index of active closure | 
| `JUMP` | `0x40` | `Jump(u16)` | Unconditional jump to bytecode byte offset or label | 
| `JUMP_IF_FALSE` | `0x41` | `JumpIfFalse(u16)` | Pop bool; jump to bytecode byte offset or label if `false` | 
| `MATCH_TAG` | `0x42` | `MatchTag(u16)` | Check variant tag index; push bool | 
| `CALL` | `0x50` | `Call(u16)` | Invoke function or closure with `N` (`u16`) arguments | 

### 4.2 Instructions without an Operand (1 Byte: 1 Opcode Byte)

Syntax: `<MNEMONIC> [@<line>]`

| Mnemonic | Hex | `Opcode` Variant | Category | 
| ----- | ----- | ----- | ----- | 
| `POP` | `0x02` | `Pop` | Stack | 
| `DUP` | `0x03` | `Dup` | Stack | 
| `ADD` | `0x20` | `Add` | Arithmetic / Concat | 
| `SUB` | `0x21` | `Sub` | Arithmetic | 
| `MUL` | `0x22` | `Mul` | Arithmetic | 
| `DIV` | `0x23` | `Div` | Arithmetic | 
| `EQ` | `0x24` | `Eq` | Comparison | 
| `LT` | `0x25` | `Lt` | Comparison | 
| `NOT` | `0x26` | `Not` | Logical | 
| `BIT_AND` | `0x28` | `BitAnd` | Bitwise | 
| `BIT_OR` | `0x29` | `BitOr` | Bitwise | 
| `BIT_XOR` | `0x2A` | `BitXor` | Bitwise | 
| `BIT_NOT` | `0x2B` | `BitNot` | Bitwise | 
| `SHL` | `0x2C` | `Shl` | Bitwise | 
| `SHR` | `0x2D` | `Shr` | Bitwise | 
| `TYPE_OF` | `0x38` | `TypeOf` | Type | 
| `RETURN` | `0x51` | `Return` | Control | 
| `HALT` | `0xFF` | `Halt` | Control | 

### 4.3 Raw Byte Escape (`BYTE`)

To represent arbitrary byte sequences in `Chunk.code` that do not align with decoded instructions (such as malformed/test bytecodes), `BYTE <u8> [@<line>]` writes a single raw `u8` byte directly into `code` and records its line in `lines`.

## 5. Constant Pool (`ConstValue`, Tags `1`–`9`)

Each entry inside `constants [ ... ]` maps to one `ConstValue` variant:

| Tag | `ConstValue` | `.kasm` Syntax | Notes | 
| ----- | ----- | ----- | ----- | 
| `1` | `Int(i64)` | `<i64>` (e.g., `10`, `-42`) | Signed 64-bit integer (`i64::from_be_bytes`) | 
| `2` | `Uint(u64)` | `<u64>u` (e.g., `10u`, `0u`) | Unsigned 64-bit integer with `u` suffix | 
| `3` | `Float(f64)` | `<float>` with decimal/exponent (e.g., `3.14`, `-0.5`, `1e5`) | IEEE-754 `f64` (`to_bits` / `from_bits`) | 
| `4` | `Bool(bool)` | `true` | `false` | Encoded as `1` or `0` byte | 
| `5` | `Str(String)` | `"<escaped-utf8>"` | Standard string escapes (`\"`, `\\`, `\n`, `\r`, `\t`, etc.) | 
| `6` | `Unit` | `unit` | Single tag byte `6` | 
| `7` | `Function(Function)` | `fn ([<type>, ...]) -> <type> { (<label_def> \| <instr>)* [constants [...]] }` | Encodes `arity` (`params.len()`), `CallableType`, and nested `Chunk` bytes | 
| `8` | `Module(Module)` | `module { "<member>": <const_value>, ... }` | Encodes member count and sorted/keyed `(String, ConstValue)` entries | 
| `9` | `Type(Type)` | `type <type_expr>` | Wraps a `Type` descriptor as a constant value | 

### Nested `Function` Chunk Rules

In `write_function`, a `Function` contains `signature: CallableType` and a nested `chunk: Chunk` serialized via `Chunk::to_bytes()`. In `.kasm`:

```
fn ([int, int]) -> int {
  LOAD_LOCAL 0 @10
  LOAD_LOCAL 1
  ADD
  RETURN

  constants [
    ...
  ]
}

```

* Parameter count and `arity` are inferred from `[int, int]`.

* The inner block has its own label table and contains instructions/labels (with optional `@<line>`) and an optional `constants [ ... ]` list for that function's own `Chunk`.

* On serialization, the inner `Chunk` is assembled into bytes (`sub`) and written with its `u32` byte length (`sub_len`), matching `read_function`.

## 6. Type Expressions (`Type`, Tags `1`–`11`)

Type expressions appear inside `type <type_expr>` constants, `fn ([...]) -> <ret>` signatures, and `struct` / `enum` schemas:

| Tag | `Type` Variant | `.kasm` Syntax | 
| ----- | ----- | ----- | 
| `1` | `Type::Int` | `int` | 
| `2` | `Type::Uint` | `uint` | 
| `3` | `Type::Float` | `float` | 
| `4` | `Type::Bool` | `bool` | 
| `5` | `Type::Str` | `str` | 
| `6` | `Type::Unit` | `unit` | 
| `7` | `Type::Callable(CallableType)` | `fn ([<param_type>, ...]) -> <return_type>` | 
| `8` | `Type::Struct(StructType)` | `struct { "<field_name>": <field_type>, ... }` | 
| `9` | `Type::Enum(EnumType)` | `enum { "<variant_name>": { "<field_name>": <field_type>, ... }, ... }` | 
| `10` | `Type::Module` | `module` | 
| `11` | `Type::Type` | `type` | 

### Notes on Compound Types

* **`fn ([...]) -> <return_type>`**: In `write_callable_type`, `arity` and `param_len` are both written as `param_types.len() as u32`; the serializer emits both from the parsed parameter slice.

* **`struct { ... }`**: Maps to `StructType { fields: BTreeMap<String, Type> }`. Field count is inferred from entries.

* **`enum { ... }`**: Maps to `EnumType { variants: BTreeMap<String, StructType> }`. Each variant's payload fields form a `StructType` (`{ "<field>": <type>, ... }`; `{}` for a unit/payloadless variant). Variant count and field counts are inferred from entries.

## 7. Complete Example

```
; Loop, module/enum setup, variant construction, tag match, and field extraction
chunk {
  ; Materializes and stores the "cfg" module
  CONST 0 @1
  MAKE_MODULE 0
  STORE_GLOBAL 1
  POP

  ; Materializes and stores the "Result" enum with an "Ok"(int) variant
  CONST 2 @8
  CONST 8
  MAKE_STRUCT 1
  CONST 7
  MAKE_ENUM 1
  STORE_GLOBAL 3
  POP

  ; Initializes the loop counter and result variables
  CONST 4 @12
  STORE_LOCAL 0
  POP
  CONST 4
  STORE_LOCAL 1
  POP

; Runs loop while the loop counter is less than `5`
loop:
  ; Jump to `done` if the loop counter is less than `5`
  LOAD_LOCAL 1 @15
  CONST 5
  LT
  JUMP_IF_FALSE done

  ; Increments the loop result by the loop counter
  LOAD_LOCAL 0
  LOAD_LOCAL 1
  ADD
  STORE_LOCAL 0
  POP

  ; Increments the loop counter by 1
  LOAD_LOCAL 1
  CONST 6
  ADD
  STORE_LOCAL 1
  POP

  ; Continue
  JUMP loop

done:
  ; Wrap the loop result in the "Result" enum's "Ok"(int) variant, and stores it in an new variable
  LOAD_GLOBAL 3 @26
  CONST 7
  CONST 8
  LOAD_LOCAL 0
  MAKE_VARIANT 1
  STORE_LOCAL 2
  POP

  ; Pattern match on the newly stored variable and check if it is of the "Ok" variant
  ; Jump to `fallback` if the pattern match does not pass
  LOAD_LOCAL 2 @29
  MATCH_TAG 7
  JUMP_IF_FALSE fallback

  ; Read from the "Ok" variant of the enum and load the wrapped value
  LOAD_LOCAL 2
  GET_VARIANT_FIELD 8
  ; Jump to `finish`
  JUMP finish

fallback:
  ; Loads `-1` if the pattern matching fails
  CONST 9

finish:
  ; Stops the VM, and return the top value
  ; The result should be `Int(10)`
  HALT

  constants [
    module {
      "version": 1,
      "inner": module {
        "scale": 2,
        "offset": fn ([int]) -> int {
          LOAD_LOCAL 0 @4
          CONST 0
          ADD
          RETURN

          constants [
            1
          ]
        }
      }
    },
    "cfg",
    type int,
    "Result",
    0,
    5,
    1,
    "Ok",
    "value",
    -1
  ]
}
```