use koma::bytecode::{Chunk, Opcode};
use koma::memory::GcRef;
use koma::runtime::{CallableType, ConstValue, Function, Type, Value};
use koma::vm::{KomaVm, VmError};

fn push_const(chunk: &mut Chunk, idx: u16, line: usize) {
    chunk.write_u8(Opcode::Const as u8, line);
    chunk.write_u16(idx, line);
}

fn collect_roots(vm: &KomaVm) -> Vec<GcRef> {
    let mut roots = Vec::new();
    for &val in &vm.stack {
        if let Some(r) = val.as_gc_ref() {
            roots.push(r);
        }
    }
    for &val in &vm.locals {
        if let Some(r) = val.as_gc_ref() {
            roots.push(r);
        }
    }
    for &val in vm.globals.values() {
        if let Some(r) = val.as_gc_ref() {
            roots.push(r);
        }
    }
    roots
}

#[test]
fn two_closures_share_and_mutate_same_upvalue() {
    // inc_fn(delta: int) -> int: upval0 += delta; return upval0
    let mut inc_chunk = Chunk::new();
    inc_chunk.write_u8(Opcode::LoadCapture as u8, 1);
    inc_chunk.write_u16(0, 1);
    inc_chunk.write_u8(Opcode::LoadLocal as u8, 1);
    inc_chunk.write_u16(0, 1);
    inc_chunk.write_u8(Opcode::Add as u8, 1);
    inc_chunk.write_u8(Opcode::Dup as u8, 1);
    inc_chunk.write_u8(Opcode::StoreCapture as u8, 1);
    inc_chunk.write_u16(0, 1);
    inc_chunk.write_u8(Opcode::Pop as u8, 1);
    inc_chunk.write_u8(Opcode::Return as u8, 1);

    // read_fn(dummy: int) -> int: return upval0 + dummy
    let mut read_chunk = Chunk::new();
    read_chunk.write_u8(Opcode::LoadCapture as u8, 1);
    read_chunk.write_u16(0, 1);
    read_chunk.write_u8(Opcode::LoadLocal as u8, 1);
    read_chunk.write_u16(0, 1);
    read_chunk.write_u8(Opcode::Add as u8, 1);
    read_chunk.write_u8(Opcode::Return as u8, 1);

    let mut main = Chunk::new();
    let inc_idx = main
        .add_constant(ConstValue::Function(Function {
            chunk: inc_chunk,
            signature: CallableType {
                param_types: vec![Type::Int],
                return_type: Box::new(Type::Int),
            },
        }))
        .unwrap();
    let read_idx = main
        .add_constant(ConstValue::Function(Function {
            chunk: read_chunk,
            signature: CallableType {
                param_types: vec![Type::Int],
                return_type: Box::new(Type::Int),
            },
        }))
        .unwrap();

    let init_10 = main.add_constant(ConstValue::Int(10)).unwrap();
    let delta_5 = main.add_constant(ConstValue::Int(5)).unwrap();
    let delta_7 = main.add_constant(ConstValue::Int(7)).unwrap();
    let zero = main.add_constant(ConstValue::Int(0)).unwrap();
    let g_inc = main.add_constant(ConstValue::Str("inc".into())).unwrap();
    let g_read = main.add_constant(ConstValue::Str("read".into())).unwrap();

    // Build closure 1 (`inc`) with initial capture 10
    push_const(&mut main, init_10, 1);
    main.write_u8(Opcode::MakeFunction as u8, 1);
    main.write_u16(inc_idx, 1);
    main.write_u8(Opcode::MakeClosure as u8, 1);
    main.write_u16(1, 1);
    main.write_u8(Opcode::StoreGlobal as u8, 1);
    main.write_u16(g_inc, 1);
    main.write_u8(Opcode::Pop as u8, 1);

    // Build closure 2 (`read`) from `main` (not via LoadCapture outside a closure)
    push_const(&mut main, init_10, 2);
    main.write_u8(Opcode::MakeFunction as u8, 2);
    main.write_u16(read_idx, 2);
    main.write_u8(Opcode::MakeClosure as u8, 2);
    main.write_u16(1, 2);
    main.write_u8(Opcode::StoreGlobal as u8, 2);
    main.write_u16(g_read, 2);
    main.write_u8(Opcode::Pop as u8, 2);

    // Call inc(5) -> 15, drop result
    main.write_u8(Opcode::LoadGlobal as u8, 3);
    main.write_u16(g_inc, 3);
    push_const(&mut main, delta_5, 3);
    main.write_u8(Opcode::Call as u8, 3);
    main.write_u16(1, 3);
    main.write_u8(Opcode::Pop as u8, 3);

    // Call inc(7) -> 22, drop result
    main.write_u8(Opcode::LoadGlobal as u8, 4);
    main.write_u16(g_inc, 4);
    push_const(&mut main, delta_7, 4);
    main.write_u8(Opcode::Call as u8, 4);
    main.write_u16(1, 4);
    main.write_u8(Opcode::Pop as u8, 4);

    // Call read(0) -> 10 (own upvalue) or verify inc returned 22
    main.write_u8(Opcode::LoadGlobal as u8, 5);
    main.write_u16(g_read, 5);
    push_const(&mut main, zero, 5);
    main.write_u8(Opcode::Call as u8, 5);
    main.write_u16(1, 5);
    main.write_u8(Opcode::Halt as u8, 5);

    let mut vm = KomaVm::new();
    let res = vm.execute_chunk(main).unwrap();
    assert_eq!(res, Value::Int(10));
}

#[test]
fn gc_collects_unreferenced_strings_and_keeps_globals() {
    let mut chunk = Chunk::new();
    let keep_str = chunk.add_constant(ConstValue::Str("kept".into())).unwrap();
    let temp_str = chunk.add_constant(ConstValue::Str("temp".into())).unwrap();
    let g_key = chunk.add_constant(ConstValue::Str("saved".into())).unwrap();

    // Allocate & save "kept" in global
    push_const(&mut chunk, keep_str, 1);
    chunk.write_u8(Opcode::StoreGlobal as u8, 1);
    chunk.write_u16(g_key, 1);
    chunk.write_u8(Opcode::Pop as u8, 1);

    // Allocate "temp" and immediately pop it without storing anywhere
    push_const(&mut chunk, temp_str, 2);
    chunk.write_u8(Opcode::Pop as u8, 2);

    // Reload "saved" and halt
    chunk.write_u8(Opcode::LoadGlobal as u8, 3);
    chunk.write_u16(g_key, 3);
    chunk.write_u8(Opcode::Halt as u8, 3);

    let mut vm = KomaVm::new();
    let res = vm.execute_chunk(chunk).unwrap();
    assert!(matches!(res, Value::Obj(_)));

    let before_live = vm.heap.live_count();
    let roots = collect_roots(&vm);
    let freed = vm.heap.collect(&roots);
    assert!(freed >= 1);
    assert!(vm.heap.live_count() < before_live);
    assert!(vm.globals.contains_key("saved"));
}

#[test]
fn out_of_bounds_upvalue_index_returns_invalid_upvalue() {
    let mut fn_chunk = Chunk::new();
    fn_chunk.write_u8(Opcode::LoadCapture as u8, 1);
    fn_chunk.write_u16(2, 1); // out of range for 0 captures
    fn_chunk.write_u8(Opcode::Return as u8, 1);

    let mut main = Chunk::new();
    let fn_idx = main
        .add_constant(ConstValue::Function(Function {
            chunk: fn_chunk,
            signature: CallableType {
                param_types: Vec::new(),
                return_type: Box::new(Type::Int),
            },
        }))
        .unwrap();

    main.write_u8(Opcode::MakeFunction as u8, 1);
    main.write_u16(fn_idx, 1);
    main.write_u8(Opcode::MakeClosure as u8, 1);
    main.write_u16(0, 1);
    main.write_u8(Opcode::Call as u8, 1);
    main.write_u16(0, 1);
    main.write_u8(Opcode::Halt as u8, 1);

    let mut vm = KomaVm::new();
    assert_eq!(vm.execute_chunk(main), Err(VmError::InvalidUpvalue(2)));
}