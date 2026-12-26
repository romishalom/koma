use koma::runtime::{Function, ConstValue, Value, CallableType, Type};
use koma::vm::KomaVm;
use koma::bytecode::Chunk;
use koma::bytecode::Opcode;

#[test]
fn closures_share_and_mutate_upvalues() {
    // Closure increments upvalue[0] by local[0], stores it back, and returns the new value
    let mut inc_chunk = Chunk::new("inc_shared");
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

    let mut main = Chunk::new("main");
    let inc_idx = main
        .add_constant(ConstValue::Function(Function {
            arity: 1,
            chunk: inc_chunk,
            signature: CallableType {
                arity: 1,
                param_types: vec![Type::Int],
                return_type: Box::new(Type::Int),
            },
        }))
        .unwrap();
    let init_val = main.add_constant(ConstValue::Int(10)).unwrap();
    let delta_val = main.add_constant(ConstValue::Int(5)).unwrap();
    let n_inc = main.add_constant(ConstValue::Str("inc".into())).unwrap();

    // 1. Push capture value (10)
    main.write_u8(Opcode::Const as u8, 1);
    main.write_u16(init_val, 1);
    // 2. Materialize FunctionObj from constant and drop the extra Const reference
    main.write_u8(Opcode::Const as u8, 1);
    main.write_u16(inc_idx, 1);
    main.write_u8(Opcode::Pop as u8, 1);
    main.write_u8(Opcode::MakeFunction as u8, 1);
    main.write_u16(inc_idx, 1);
    // 3. MakeClosure pops FunctionObj first, then capture Int(10)
    main.write_u8(Opcode::MakeClosure as u8, 1);
    main.write_u16(1, 1);
    main.write_u8(Opcode::StoreGlobal as u8, 1);
    main.write_u16(n_inc, 1);
    main.write_u8(Opcode::Pop as u8, 1);

    // Call inc(5) -> 15
    main.write_u8(Opcode::LoadGlobal as u8, 2);
    main.write_u16(n_inc, 2);
    main.write_u8(Opcode::Const as u8, 2);
    main.write_u16(delta_val, 2);
    main.write_u8(Opcode::Call as u8, 2);
    main.write_u16(1, 2);
    main.write_u8(Opcode::Halt as u8, 2);

    let mut vm = KomaVm::new();
    let res = vm.execute_chunk(main).unwrap();
    assert_eq!(res, Value::Int(15));
}