# koma

[![Rust](https://img.shields.io/badge/language-Rust-dea584?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Edition](https://img.shields.io/badge/edition-2021-informational)](https://doc.rust-lang.org/edition-guide/)
[![Bytecode](https://img.shields.io/badge/bytecode-.kbc%20%28KOMA%29-blue)](#bytecode--assembly)
[![Assembly](https://img.shields.io/badge/assembly-.kasm-teal)](#bytecode--assembly)
[![GC](https://img.shields.io/badge/memory-Mark%20%26%20Sweep%20GC-success)](#architecture)

A stack-based virtual machine and bytecode toolchain for **Koma**, written in Rust. It executes compiled `.kbc` chunks (`KOMA` magic header), supports closures with shared/mutable upvalues, validates struct and variant schemas at construction time, enforces explicit shift bounds, and disassembles/assembles `.kasm` text.

---

## Features

* **Stack & Frame Execution:** Call frames, local/global `:=` bindings, arithmetic/bitwise instructions, jumps, tag matching, and `TypeOf`.
* **Shared & Mutable Upvalues:** Closures capture heap-allocated `UpvalueObj` cells (`LoadCapture` / `StoreCapture`) so closures can read and mutate shared state.
* **Schema & Variant Checks:** `MakeInstance` validates struct field sets against the target `StructObj`, and `MakeVariant` checks variant tags against the target `EnumObj`.
* **Strict Bit Shifts:** `Shl` and `Shr` accept shift counts in `0..64` and return `VmError::InvalidShift` for out-of-range values.
* **Module Loading & `.kasm` Tooling:** Load `.kbc` modules via `--module name=path.kbc`, disassemble to `.kasm`, and assemble `.kasm` text back into a `Chunk`.

---

## Project Layout

```text
koma-vm/
├── Cargo.toml
├── src/
│   ├── main.rs
│   ├── lib.rs
│   ├── bytecode.rs
│   ├── memory.rs
│   ├── runtime.rs
│   ├── vm.rs
│   ├── debug.rs
│   └── cli.rs
└── tests/
    ├── vm_execution.rs
    ├── gc_and_upvalues.rs
    └── bytecode_and_cli.rs
```

---

## Building & Testing

Build the crate and run the integration test suite:

```bash
cargo build
cargo test
```

Run a specific integration test target:

```bash
cargo test --test gc_and_upvalues
cargo test --test bytecode_and_cli
```

---

## CLI Usage

Execute a `.kbc` program with optional module imports, `.kasm` output, and heap/GC stats:

```bash
cargo run -- <program.kbc> [--module name=mod.kbc] [--kasm] [--out-kasm out.kasm] [--stats]
```

| Flag | Description |
| :--- | :--- |
| `--module <name=path.kbc>` (`-m`) | Executes a `.kbc` module and registers its `:=` globals as a `ModuleObj` under `<name>` |
| `--kasm` / `--disasm` | Prints `.kasm` disassembly of the entry chunk to stdout |
| `--out-kasm <path.kasm>` | Writes `.kasm` disassembly of the entry chunk to a file |
| `--stats` | Prints live object count, GC collection count, and reclaimed object count |

---

## Bytecode & Assembly

* **Binary format (`.kbc`):** Starts with the 4-byte `KOMA` magic header followed by format version, chunk name, bytecode buffer, line table, and constant pool (`Int`, `Float`, `Bool`, `Str`, `Unit`, `Function`, `Type`).
* **Assembly format (`.kasm`):** Human-readable text supporting `.chunk "..."`, `.const` directives, `.byte` directives, and instruction mnemonics with optional operands.

---

## License

Licensed under the MIT License. See [`LICENSE`](/LICENSE) for details.