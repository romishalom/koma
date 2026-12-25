//! Runs Koma bytecode chunks from the command line.

use crate::bytecode::Chunk;
use crate::bytecode::Opcode;
use crate::debug::disassemble_chunk;
use crate::runtime::{CallableType, ConstValue, Function, Type};
use crate::vm::KomaVm;

/// Executes the CLI runner using the provided argument iterator.
pub fn run_cli<I>(args: I) -> Result<(), String>
where
    I: Iterator<Item = String>,
{
    let flags: Vec<String> = args.collect();
    let show_disasm = flags.iter().any(|a| a == "--disasm");

    let chunk = build_demo_chunk()?;
    if show_disasm {
        println!("{}", disassemble_chunk(&chunk));
    }

    let mut vm = KomaVm::new();
    let result = vm.execute_chunk(chunk).map_err(|e| e.to_string())?;
    println!(
        "result: {result:?} (live heap objects: {})",
        vm.heap.live_count()
    );
    Ok(())
}

fn build_demo_chunk() -> Result<Chunk, String> {
    let mut chunk = Chunk::new("main");

    let mut fn_chunk = Chunk::new("double_plus_ten");
    fn_chunk.write_u8(Opcode::LoadLocal as u8, 1);
    fn_chunk.write_u16(0, 1);
    let two_idx = fn_chunk.add_constant(ConstValue::Int(2))?;
    fn_chunk.write_u8(Opcode::Const as u8, 1);
    fn_chunk.write_u16(two_idx, 1);
    fn_chunk.write_u8(Opcode::Mul as u8, 1);
    let ten_idx = fn_chunk.add_constant(ConstValue::Int(10))?;
    fn_chunk.write_u8(Opcode::Const as u8, 1);
    fn_chunk.write_u16(ten_idx, 1);
    fn_chunk.write_u8(Opcode::Add as u8, 1);
    fn_chunk.write_u8(Opcode::Return as u8, 1);

    let fn_const_idx = chunk.add_constant(ConstValue::Function(Function {
        arity: 1,
        chunk: fn_chunk,
        signature: CallableType {
            arity: 1,
            param_types: vec![Type::Int],
            return_type: Box::new(Type::Int),
        },
    }))?;
    let fn_name_idx = chunk.add_constant(ConstValue::Str("double_plus_ten".to_string()))?;

    chunk.write_u8(Opcode::Const as u8, 2);
    chunk.write_u16(fn_const_idx, 2);
    chunk.write_u8(Opcode::MakeFunction as u8, 2);
    chunk.write_u16(fn_const_idx, 2);
    chunk.write_u8(Opcode::StoreGlobal as u8, 2);
    chunk.write_u16(fn_name_idx, 2);
    chunk.write_u8(Opcode::Pop as u8, 2);

    chunk.write_u8(Opcode::LoadGlobal as u8, 3);
    chunk.write_u16(fn_name_idx, 3);
    let arg_idx = chunk.add_constant(ConstValue::Int(21))?;
    chunk.write_u8(Opcode::Const as u8, 3);
    chunk.write_u16(arg_idx, 3);
    chunk.write_u8(Opcode::Call as u8, 3);
    chunk.write_u16(1, 3);
    chunk.write_u8(Opcode::Halt as u8, 3);

    Ok(chunk)
}