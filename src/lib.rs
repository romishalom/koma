//! Koma virtual machine crate root.
//!
//! Koma is the bytecode-executed virtual machine for the Fuji programming language and ecosystem.
//! first-class functions, closures, types, and modules, explicit sum/variant
//! values instead of `null`, explicit error handling instead of exceptions, and
//! a mark-and-sweep garbage-collected heap.

/// Bytecode opcodes, chunk containers, and binary encoding/decoding.
pub mod bytecode;
/// Command-line entry point and demo execution runner.
pub mod cli;
/// Human-readable bytecode disassembly utilities.
pub mod debug;
/// Garbage-collected heap and reference types.
pub mod memory;
/// Runtime value, type, function, closure, struct, enum, and module definitions.
pub mod runtime;
/// Stack-based virtual machine execution engine and call frames.
pub mod vm;

// Re-exports
pub use vm::KomaVm;
pub use vm::VmError;