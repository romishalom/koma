# Koma VM, `.kbc`, `.kasm`, and CLI Specification

## 1. Overview & Execution Model

Koma (`koma`) is a stack-based virtual machine written in Rust with explicit runtime error values (`VmError`), no `null`, and no exceptions. Every instruction executes against a `KomaVm` instance backed by a mark-and-sweep garbage-collected heap (`GcHeap`).

### 1.1 Value & Type Model

- **Stack & binding values (`Value`):**
  - `Int(i64)` — 64-bit signed integer.
  - `Uint(u64)` — 64-bit unsigned integer.
  - `Float(f64)` — 64-bit IEEE-754 floating-point number.
  - `Bool(bool)` — boolean value.
  - `Unit` — unit value returned when a binding or void-like operation completes.
  - `Obj(GcRef)` — reference into the garbage-collected heap.
- **Heap object kinds (`HeapObject`):**
  - `Str(String)` — UTF-8 string value.
  - `Function(FunctionObj)` — standalone function with name, arity, bytecode `Chunk`, and `CallableType` signature.
  - `Upvalue(UpvalueObj)` — mutable heap cell storing a `Value`, shareable across closures.
  - `Closure(ClosureObj)` — references a target `FunctionObj` (`GcRef`) and zero or more `UpvalueObj` cells (`Vec<GcRef>`).
  - `Struct(StructObj)` — first-class struct schema object created via `MakeStruct`.
  - `Enum(EnumObj)` — first-class enum schema object created via `MakeEnum`.
  - `Instance(InstanceObj)` — runtime struct instance referencing a `StructObj` schema and holding named field values.
  - `Variant(VariantObj)` — runtime enum variant referencing an `EnumObj` schema, a variant `tag`, and named `payload` fields.
  - `Module(ModuleObj)` — first-class module containing named `:=` bindings.
  - `Type(Type)` — first-class runtime type value produced by `TypeOf` or stored in constants.

### 1.2 Call Frames, Locals, and Upvalues

- **Call frames (`CallFrame`):** Each invocation pushes a `CallFrame` storing `callee_ref`, `function_ref`, `ip` (instruction pointer), and `base_slot` (offset into the VM's flat `locals` vector).
- **Local bindings (`:=`):** `StoreLocal(slot)` writes to `locals[base_slot + slot]` and pushes `Value::Unit`; `LoadLocal(slot)` reads from `locals[base_slot + slot]` (defaulting unset slots to `Value::Unit`).
- **Global bindings (`:=`):** `StoreGlobal(name_idx)` binds the popped value into `vm.globals[name]` and pushes `Value::Unit`; `LoadGlobal(name_idx)` looks up `vm.globals[name]` or returns `VmError::MissingBinding`.
- **Closures & shared upvalues:** `MakeClosure(upvalue_count)` pops the target `FunctionObj` and `upvalue_count` capture values (in reverse order). If a capture is already a `GcRef` to an `UpvalueObj`, that `GcRef` is reused so multiple closures can read (`LoadCapture`) and mutate (`StoreCapture`) shared state. Any other capture value is wrapped in a new `UpvalueObj` on the heap.

### 1.3 Schema Verification & Shift Semantics

- **Struct instantiation (`MakeInstance(field_count)`):** Pops `field_count` `(key, value)` pairs and the target `StructObj`. Verifies that `struct_ref` points to a `HeapObject::Struct`, rejects duplicate keys, and checks that the supplied field set matches the schema's field keys (`VmError::MissingField` if any expected key is missing or field count differs).
- **Variant instantiation (`MakeVariant(field_count)`):** Pops `field_count` `(key, value)` payload pairs, a string `tag`, and the target `EnumObj`. Verifies that `enum_type_ref` points to a `HeapObject::Enum` and that `tag` exists in `EnumObj.variants` (`VmError::MissingField` otherwise).
- **Bitwise shifts (`Shl`, `Shr`):** Pop shift count `b` (either `Int` or `Uint`) and value `a` (either `Int` or `Uint`). Requires $0 \le b < 64$; out-of-range shift counts return `VmError::InvalidShift(b)` rather than silently wrapping modulo 64.

---

## 2. Binary Bytecode Format (`.kbc`)

All multi-byte integers in `.kbc` are serialized in **big-endian** byte order.

### 2.1 Binary Layout

1. **Magic Header (`[u8; 4]`):** Must be `b"KOMA"` (`0x4B 0x4F 0x4D 0x41`).
2. **Version (`u16`):** Currently `1`.
3. **Bytecode Stream (`u32` length + `[u8; code_len]`):** Contiguous opcodes and `u16` big-endian operands.
4. **Line Table (`u32` length + `[u32; lines_len]`):** Source line number per byte in the bytecode stream.
5. **Constant Pool (`u32` length + `ConstValue[]`):** Sequence of tagged constants.

### 2.2 Constant Pool Tags (`ConstValue`)

| Tag | Variant | Payload Encoding |
| :--- | :--- | :--- |
| `1` | `Int(i64)` | Big-endian `i64` (8 bytes) |
| `2` | `Uint(u64)` | Big-endian `u64` (8 bytes) |
| `3` | `Float(f64)` | Big-endian `f64::to_bits()` `u64` (8 bytes) |
| `4` | `Bool(bool)` | `0x00` for `false`, `0x01` for `true` |
| `5` | `Str(String)` | Big-endian `u32` byte length + UTF-8 bytes |
| `6` | `Unit` | No additional bytes |
| `7` | `Function(Function)` | `u32` arity, `CallableType`, `u32` sub-chunk byte length + nested `.kbc` `Chunk` |
| `8` | `Module(Module)` | `u32` member count, entry list of UTF-8 name bytes paired with `ConstValue` payload |
| `9` | `Type(Type)` | Tagged `Type` (`Int`, `Uint`, `Float`, `Bool`, `Str`, `Unit`, `Callable`, `Struct`, `Enum`, `Module`, `Type`) |

---

## 3. Assembly Text Format (`.kasm`)

`.kasm` is the human-readable textual assembly format for Koma bytecode chunks, implemented in `src/debug/assembler.rs` (`assemble_chunk`, `parse_type`) and `src/debug/disassembler.rs` (`disassemble_chunk`).

### 3.1 Summary of Syntax & Features

- **Top-level block:** `chunk { ... }` with optional `magic "<4-byte-ascii>"` (defaults to `"KOMA"`) and `version <u16>` (defaults to `1`), instructions/raw bytes/labels, and an optional `constants [ ... ]` list.
- **Line annotations (`@<line>`):** Optional `@<line>` on instructions or `BYTE <u8>` sets the active line number across all bytes of that instruction and carries forward until changed (defaulting to `1`).
- **Symbolic jump labels:** Per-chunk `<ident>:` labels record `code.len()` byte offsets and resolve forward or backward references on `JUMP` and `JUMP_IF_FALSE` into big-endian `u16` byte offsets without changing `.kbc` binary format.
- **Constant pool & types:** Supports `Int`, `Uint`, `Float`, `Bool`, `Str`, `Unit`, nested `fn ([...]) -> <ret> { ... }` chunks, `module { "<member>": <const>, ... }`, and `type <type_expr>` descriptors.
- **Comments:** Line comments start with `;` or `//` and run to the end of the line.

For the full `.kasm` v1.0 specification—including exact grammar rules, opcode tables, constant tags `1`–`9`, type tags `1`–`11`, and complete examples—see [`KASM-SPEC.md`](./KASM-SPEC.md).

---

## 4. Command-Line Interface (`koma`)

The `koma` CLI (`src/cli/mod.rs` and `src/cli/runner.rs`) parses flags and positional arguments via `parse_cli_args`, renders documentation via `help_text`, loads modules via `load_module_into_vm`, and executes commands via `run_cli`.

### 4.1 Synopsis

```text
koma <file.kbc|file.kasm> [OPTIONS]
koma --assemble <input.kasm> [OPTIONS]
koma -h | --help
```

### 4.2 Supported Flags & Arguments

| Flag / Argument | Short | Description |
| :--- | :--- | :--- |
| `<file.kbc\|file.kasm>` | — | Positional entry file. `.kbc` files are decoded via `Chunk::from_bytes`; `.kasm` files are assembled via `assemble_chunk` (or auto-detected by `KOMA` magic header if the extension is omitted). |
| `--assemble <input.kasm>` | `-a` | Explicitly reads and assembles `<input.kasm>` as the target chunk. Cannot be combined with a positional entry file. |
| `--out <path>` | — | Writes output according to file extension: `.kbc` writes binary bytecode; `.kasm` writes disassembled text. Rejects other extensions. |
| `--out-kbc <output.kbc>` | — | Serializes the chunk to `<output.kbc>` using the big-endian `KOMA` binary format. |
| `--out-kasm <output.kasm>` | — | Writes disassembled `.kasm` text of the chunk to `<output.kasm>`. |
| `--kasm` / `--disasm` | `-d` | Prints `.kasm` disassembly of the chunk to `stdout`. |
| `--module <name=path>` | `-m` | Pre-loads a `.kbc` or `.kasm` module in an isolated child `KomaVm`, copies its `:=` globals into a `ModuleObj`, and binds it under `<name>` in `vm.globals`. Repeatable. |
| `--no-run` | — | Stops after assembling, disassembling, or writing output files without running the chunk on the VM. |
| `--stats` | `-s` | After execution, prints `live_objects`, `gc_collections`, and `gc_freed` from `vm.heap`. |
| `--help` | `-h` | Prints `help_text()` to `stdout` and exits with status `0`. |

### 4.3 Execution, Isolation & Error Handling

- **Help behavior:** Passing `-h` or `--help` prints `help_text()` and returns `Ok(())` without requiring an input file.
- **Module isolation:** Each `-m` / `--module name=path` runs in its own clean `KomaVm` so module initialization does not leave stray values on the caller's operand stack or call frames; only `vm.globals` entries are exported onto the resulting `ModuleObj`.
- **Exit status:** Any parse error, unsupported `--out` extension, file I/O error, `.kbc`/`.kasm` error, or `VmError` prints to `stderr` and exits with status `1`. Successful execution prints `result: <Value>` to `stdout` and exits with `0`.