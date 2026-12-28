# koma

[![Rust](https://img.shields.io/badge/language-Rust-dea584?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Edition](https://img.shields.io/badge/edition-2021-informational)](https://doc.rust-lang.org/edition-guide/)
[![Bytecode](https://img.shields.io/badge/bytecode-.kbc-blue)](#documentation)
[![Assembly](https://img.shields.io/badge/assembly-.kasm-teal)](#documentation)
[![GC](https://img.shields.io/badge/memory-Mark%20%26%20Sweep%20GC-success)](#features)

A stack-based virtual machine and bytecode toolchain written in Rust for the **Fuji** programming language and ecosystem. It executes compiled `.kbc` chunks (`KOMA` magic header), supports closures with shared/mutable upvalues, validates struct and variant schemas at construction time, enforces explicit shift bounds, and disassembles/assembles `.kasm` text with symbolic jump labels and `@<line>` annotations.

---

## Documentation

For detailed design and format specifications, see:

- **[`SPEC.md`](./docs/SPEC.md)** — Koma VM execution model, value/type and heap object model, call frames and shared upvalues, schema/variant verification, shift bounds, `.kbc` binary bytecode format, and `koma` CLI behavior.
- **[`KASM-SPEC.md`](./docs/KASM-SPEC.md)** — Koma Assembly (`.kasm`) v1.0 specification, including `chunk { ... }` structure, `@<line>` line table expansion, per-chunk symbolic jump labels, all `Opcode` mnemonics, constant pool tags `1`–`9` (nested `fn` chunks, `module` maps, and `type` descriptors), and type expressions.

---

## Features

- **Stack & Frame Execution:** Call frames, local/global `:=` bindings, arithmetic/bitwise instructions, jumps, tag matching, and `TypeOf`.
- **Shared & Mutable Upvalues:** Closures capture heap-allocated `UpvalueObj` cells (`LoadCapture` / `StoreCapture`) so closures can read and mutate shared state.
- **Schema & Variant Checks:** `MakeInstance` validates struct field sets against the target `StructObj`, and `MakeVariant` checks variant tags against the target `EnumObj`.
- **Strict Bit Shifts:** `Shl` and `Shr` accept shift counts in `0..64` and return `VmError::InvalidShift` for out-of-range values.
- **Module Loading & `.kasm` Tooling:** Load `.kbc` or `.kasm` modules via `--module name=path`, use symbolic labels and `@<line>` in `.kasm`, disassemble `.kbc` to `.kasm`, and assemble `.kasm` text back into a `Chunk`.

---

## Installation

Install the latest version of the VM's command line interface (CLI) from [GitHub Releases](https://github.com/romishalom/koma/releases/latest).

For more details regarding installation and building from source visit [`INSTALL.md`](/docs/INSTALL.md).

---

## Project Layout

```text
koma/
├── Cargo.toml
├── docs/
│   ├── SPEC.md
│   ├── KASM-SPEC.md
├── src/
│   ├── main.rs
│   ├── lib.rs
│   ├── bytecode.rs
│   ├── memory.rs
│   ├── runtime.rs
│   ├── vm.rs
│   ├── debug.rs
│   └── cli.rs
├── tests/
│   ├── vm_execution.rs
│   ├── gc_and_upvalues.rs
│   └── bytecode_and_cli.rs
└── examples/
    ├── add.kasm
    ├── math.kasm
    └── order_pricing.kasm
```

---

## CLI Usage

Run a `.kbc` or `.kasm` file, load modules, or write `.kbc`/`.kasm` outputs:

```bash
koma <file.kbc|file.kasm> [-m name=path] [--out out.kbc|out.kasm] [-d] [--no-run] [-s]
koma -a <input.kasm> [--out-kbc out.kbc] [--out-kasm out.kasm] [--no-run]
koma -h
```

| Flag | Description |
| :--- | :--- |
| `-a`, `--assemble <file.kasm>` | Assemble a `.kasm` source file as the target chunk |
| `-m`, `--module <name=path>` | Load a `.kbc` or `.kasm` module into globals as `<name>` |
| `--out <path>` | Write `.kbc` or `.kasm` output based on file extension |
| `--out-kbc <path>` / `--out-kasm <path>` | Write serialized `.kbc` bytecode or disassembled `.kasm` text |
| `-d`, `--kasm`, `--disasm` | Print `.kasm` disassembly to `stdout` |
| `--no-run` | Stop after assembling or disassembling without executing |
| `-s`, `--stats` | Print live object, GC collection, and reclaimed counts |
| `-h`, `--help` | Show CLI help and exit |

For full flag semantics, exit status behavior, and format details, read [`SPEC.md`](./SPEC.md) and [`KASM-SPEC.md`](./KASM-SPEC.md).

---

## License

Licensed under the MIT License. See [`LICENSE`](/LICENSE) for details.
