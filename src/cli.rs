//! CLI runner for `koma` supporting `.kbc` and `.kasm` execution,
//! module loading, assembling, disassembling, and GC/execution stats.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::bytecode::Chunk;
use crate::debug::assemble_chunk;
use crate::debug::disassemble_chunk;
use crate::runtime::{HeapObject, ModuleObj, Value};
use crate::vm::KomaVm;

/// Parsed CLI options for `koma`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOptions {
    /// Optional positional entry file (`.kbc` or `.kasm`).
    pub entry_file: Option<PathBuf>,
    /// Optional `.kasm` file to assemble via `--assemble`.
    pub assemble_kasm: Option<PathBuf>,
    /// Optional output path for assembled `.kbc` binary via `--out-kbc`.
    pub out_kbc: Option<PathBuf>,
    /// Modules to pre-load before running entry bytecode: `(module_name, path)`.
    pub modules: Vec<(String, PathBuf)>,
    /// Print `.kasm` disassembly to stdout.
    pub print_kasm: bool,
    /// Optional output path to write `.kasm` assembly.
    pub out_kasm: Option<PathBuf>,
    /// Skip executing the program (useful when only assembling or disassembling).
    pub no_run: bool,
    /// Print execution and GC statistics.
    pub stats: bool,
}

/// Parses CLI flags and positional arguments into [`CliOptions`].
pub fn parse_cli_args<I>(args: I) -> Result<CliOptions, String>
where
    I: Iterator<Item = String>,
{
    let mut opts = CliOptions::default();
    let mut iter = args.peekable();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--kasm" | "--disasm" => {
                opts.print_kasm = true;
            }
            "--no-run" => {
                opts.no_run = true;
            }
            "--stats" => {
                opts.stats = true;
            }
            "--assemble" => {
                let path = iter
                    .next()
                    .ok_or_else(|| "--assemble requires a `.kasm` file path".to_string())?;
                opts.assemble_kasm = Some(PathBuf::from(path));
            }
            "--out-kbc" => {
                let path = iter
                    .next()
                    .ok_or_else(|| "--out-kbc requires a `.kbc` file path".to_string())?;
                opts.out_kbc = Some(PathBuf::from(path));
            }
            "--out-kasm" => {
                let path = iter
                    .next()
                    .ok_or_else(|| "--out-kasm requires a `.kasm` file path".to_string())?;
                opts.out_kasm = Some(PathBuf::from(path));
            }
            "--module" | "-m" => {
                let spec = iter
                    .next()
                    .ok_or_else(|| "--module requires `<name>=<path>`".to_string())?;
                let (name, path_str) = spec
                    .split_once('=')
                    .ok_or_else(|| format!("invalid module spec `{spec}`; expected `<name>=<path>`"))?;
                if name.is_empty() || path_str.is_empty() {
                    return Err(format!("invalid module spec `{spec}`"));
                }
                opts.modules.push((name.to_string(), PathBuf::from(path_str)));
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag `{other}`"));
            }
            path => {
                if opts.entry_file.is_some() {
                    return Err(format!("unexpected extra argument `{path}`"));
                }
                opts.entry_file = Some(PathBuf::from(path));
            }
        }
    }

    Ok(opts)
}

/// Loads a `.kbc` binary or `.kasm` assembly file into a [`Chunk`].
pub fn load_chunk_from_path(path: &Path) -> Result<Chunk, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());

    match ext.as_deref() {
        Some("kasm") => {
            let source = fs::read_to_string(path)
                .map_err(|e| format!("failed to read assembly `{}`: {e}", path.display()))?;
            assemble_chunk(&source)
        }
        Some("kbc") => {
            let bytes = fs::read(path)
                .map_err(|e| format!("failed to read bytecode `{}`: {e}", path.display()))?;
            Chunk::from_bytes(&bytes)
        }
        _ => {
            let bytes = fs::read(path)
                .map_err(|e| format!("failed to read `{}`: {e}", path.display()))?;
            if bytes.starts_with(b"KOMA") {
                Chunk::from_bytes(&bytes)
            } else {
                let source = String::from_utf8(bytes)
                    .map_err(|e| format!("failed to decode `{}` as UTF-8: {e}", path.display()))?;
                assemble_chunk(&source)
            }
        }
    }
}

/// Runs the CLI using the supplied argument iterator.
pub fn run_cli<I>(args: I) -> Result<(), String>
where
    I: Iterator<Item = String>,
{
    let opts = parse_cli_args(args)?;

    let chunk = if let Some(asm_path) = &opts.assemble_kasm {
        let source = fs::read_to_string(asm_path)
            .map_err(|e| format!("failed to read assembly `{}`: {e}", asm_path.display()))?;
        assemble_chunk(&source)?
    } else if let Some(entry_path) = &opts.entry_file {
        load_chunk_from_path(entry_path)?
    } else {
        return Err(
            "usage: koma <file.kbc|file.kasm> [--assemble in.kasm] [--out-kbc out.kbc] [--out-kasm out.kasm] [--kasm] [--module name=path] [--no-run] [--stats]"
                .to_string(),
        );
    };

    if let Some(out_kbc_path) = &opts.out_kbc {
        let encoded = chunk.to_bytes()?;
        fs::write(out_kbc_path, encoded)
            .map_err(|e| format!("failed to write `{}`: {e}", out_kbc_path.display()))?;
    }

    if opts.print_kasm {
        println!("{}", disassemble_chunk(&chunk));
    }
    if let Some(out_kasm_path) = &opts.out_kasm {
        let asm = disassemble_chunk(&chunk);
        fs::write(out_kasm_path, asm)
            .map_err(|e| format!("failed to write `{}`: {e}", out_kasm_path.display()))?;
    }

    if opts.no_run {
        return Ok(());
    }

    let mut vm = KomaVm::new();
    for (mod_name, mod_path) in &opts.modules {
        load_module_into_vm(&mut vm, mod_name, mod_path)?;
    }

    let result = vm.execute_chunk(chunk).map_err(|e| e.to_string())?;
    println!("result: {result:?}");
    if opts.stats {
        println!(
            "stats: live_objects={} gc_collections={} gc_freed={}",
            vm.heap.live_count(),
            vm.heap.collections_count(),
            vm.heap.freed_count()
        );
    }
    Ok(())
}

/// Loads a `.kbc` or `.kasm` module file, executes it in a clean child VM state, and binds its
/// exported `:=` globals into a [`ModuleObj`] registered under `mod_name` in `vm.globals`.
pub fn load_module_into_vm(
    vm: &mut KomaVm,
    mod_name: &str,
    mod_path: &Path,
) -> Result<(), String> {
    let chunk = load_chunk_from_path(mod_path)?;

    let mut mod_vm = KomaVm::new();
    let _ = mod_vm.execute_chunk(chunk).map_err(|e| e.to_string())?;

    let mut exported = BTreeMap::new();
    for (k, v) in &mod_vm.globals {
        let cloned_val = clone_value_into_heap(&mod_vm, *v, vm)?;
        exported.insert(k.clone(), cloned_val);
    }

    let mod_ref = vm.heap.alloc(HeapObject::Module(ModuleObj {
        name: mod_name.to_string(),
        bindings: exported,
    }));
    vm.globals.insert(mod_name.to_string(), Value::Obj(mod_ref));
    Ok(())
}

fn clone_value_into_heap(
    src_vm: &KomaVm,
    val: Value,
    dst_vm: &mut KomaVm,
) -> Result<Value, String> {
    match val {
        Value::Int(i) => Ok(Value::Int(i)),
        Value::Float(f) => Ok(Value::Float(f)),
        Value::Bool(b) => Ok(Value::Bool(b)),
        Value::Unit => Ok(Value::Unit),
        Value::Obj(r) => {
            let obj = src_vm
                .heap
                .get(r)
                .ok_or_else(|| format!("invalid heap ref {} during module import", r.0))?
                .clone();
            let new_ref = dst_vm.heap.alloc(obj);
            Ok(Value::Obj(new_ref))
        }
    }
}