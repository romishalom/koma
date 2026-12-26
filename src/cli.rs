//! CLI runner for `koma-vm` supporting `.kbc` execution, module loading, and `.kasm` output.

use std::fs;
use std::path::PathBuf;

use crate::bytecode::Chunk;
use crate::debug::disassemble_chunk;
use crate::runtime::{HeapObject, ModuleObj, Value};
use crate::vm::KomaVm;

/// Parsed CLI options for `koma-vm`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOptions {
    /// Path to the entry `.kbc` bytecode file.
    pub entry_kbc: Option<PathBuf>,
    /// Modules to pre-load before running entry bytecode: `(module_name, path_to_kbc)`.
    pub modules: Vec<(String, PathBuf)>,
    /// Print `.kasm` disassembly to stdout.
    pub print_kasm: bool,
    /// Optional output path to write `.kasm` assembly.
    pub out_kasm: Option<PathBuf>,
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
            "--stats" => {
                opts.stats = true;
            }
            "--out-kasm" => {
                let path = iter
                    .next()
                    .ok_or_else(|| "--out-kasm requires a file path".to_string())?;
                opts.out_kasm = Some(PathBuf::from(path));
            }
            "--module" | "-m" => {
                let spec = iter
                    .next()
                    .ok_or_else(|| "--module requires `<name>=<path.kbc>`".to_string())?;
                let (name, path_str) = spec
                    .split_once('=')
                    .ok_or_else(|| format!("invalid module spec `{spec}`; expected `<name>=<path.kbc>`"))?;
                if name.is_empty() || path_str.is_empty() {
                    return Err(format!("invalid module spec `{spec}`"));
                }
                opts.modules.push((name.to_string(), PathBuf::from(path_str)));
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag `{other}`"));
            }
            path => {
                if opts.entry_kbc.is_some() {
                    return Err(format!("unexpected extra argument `{path}`"));
                }
                opts.entry_kbc = Some(PathBuf::from(path));
            }
        }
    }

    Ok(opts)
}

/// Runs the CLI using the supplied argument iterator.
pub fn run_cli<I>(args: I) -> Result<(), String>
where
    I: Iterator<Item = String>,
{
    let opts = parse_cli_args(args)?;
    let entry_path = opts
        .entry_kbc
        .ok_or_else(|| "usage: koma-vm <program.kbc> [--module name=mod.kbc] [--kasm] [--out-kasm out.kasm] [--stats]".to_string())?;

    let entry_bytes = fs::read(&entry_path)
        .map_err(|e| format!("failed to read `{}`: {e}", entry_path.display()))?;
    let entry_chunk = Chunk::from_bytes(&entry_bytes)?;

    if opts.print_kasm {
        println!("{}", disassemble_chunk(&entry_chunk));
    }
    if let Some(out_path) = &opts.out_kasm {
        let asm = disassemble_chunk(&entry_chunk);
        fs::write(out_path, asm)
            .map_err(|e| format!("failed to write `{}`: {e}", out_path.display()))?;
    }

    let mut vm = KomaVm::new();
    for (mod_name, mod_path) in &opts.modules {
        load_module_into_vm(&mut vm, mod_name, mod_path)?;
    }

    let result = vm.execute_chunk(entry_chunk).map_err(|e| e.to_string())?;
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

/// Loads a `.kbc` module file, executes it in a clean child VM state, and binds its
/// exported `:=` globals into a [`ModuleObj`] registered under `mod_name` in `vm.globals`.
pub fn load_module_into_vm(
    vm: &mut KomaVm,
    mod_name: &str,
    mod_path: &PathBuf,
) -> Result<(), String> {
    let bytes = fs::read(mod_path)
        .map_err(|e| format!("failed to read module `{}`: {e}", mod_path.display()))?;
    let chunk = Chunk::from_bytes(&bytes)?;

    let mut mod_vm = KomaVm::new();
    let _ = mod_vm.execute_chunk(chunk).map_err(|e| e.to_string())?;

    let mut exported = std::collections::BTreeMap::new();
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