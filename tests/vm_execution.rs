use koma::bytecode::Chunk;
use koma::bytecode::Opcode;
use koma::runtime::{CallableType, ConstValue, Function, Type, Value};
use koma::vm::{KomaVm, VmError};

#[test]
fn executes_function_and_bitwise_operations() {
    let mut fn_chunk = Chunk::new("combine");
    // param 0: value, param 1: shift
    fn_chunk.write_u8(Opcode::LoadLocal as u8, 1);
    fn_chunk.write_u16(0, 1);
    fn_chunk.write_u8(Opcode::LoadLocal as u8, 1);
    fn_chunk.write_u16(1, 1);
    fn_chunk.write_u8(Opcode::Shl as u8, 1);
    fn_chunk.write_u8(Opcode::Return as u8, 1);

    let mut main = Chunk::new("main");
    let fn_idx = main
        .add_constant(ConstValue::Function(Function {
            arity: 2,
            chunk: fn_chunk,
            signature: CallableType {
                arity: 2,
                param_types: vec![Type::Int, Type::Int],
                return_type: Box::new(Type::Int),
            },
        }))
        .unwrap();
    let fn_name = main.add_constant(ConstValue::Str("combine".into())).unwrap();
    let base_val = main.add_constant(ConstValue::Int(3)).unwrap();
    let shift_val = main.add_constant(ConstValue::Int(4)).unwrap();

    main.write_u8(Opcode::Const as u8, 1);
    main.write_u16(fn_idx, 1);
    main.write_u8(Opcode::MakeFunction as u8, 1);
    main.write_u16(fn_idx, 1);
    main.write_u8(Opcode::StoreGlobal as u8, 1);
    main.write_u16(fn_name, 1);
    main.write_u8(Opcode::Pop as u8, 1);

    main.write_u8(Opcode::LoadGlobal as u8, 2);
    main.write_u16(fn_name, 2);
    main.write_u8(Opcode::Const as u8, 2);
    main.write_u16(base_val, 2);
    main.write_u8(Opcode::Const as u8, 2);
    main.write_u16(shift_val, 2);
    main.write_u8(Opcode::Call as u8, 2);
    main.write_u16(2, 2);
    main.write_u8(Opcode::Halt as u8, 2);

    let mut vm = KomaVm::new();
    let out = vm.execute_chunk(main).unwrap();
    assert_eq!(out, Value::Int(48));
}

#[test]
fn rejects_out_of_range_shift_and_enforces_struct_schema() {
    let mut bad_shift = Chunk::new("bad_shift");
    let a = bad_shift.add_constant(ConstValue::Int(1)).unwrap();
    let s = bad_shift.add_constant(ConstValue::Int(64)).unwrap();
    bad_shift.write_u8(Opcode::Const as u8, 1);
    bad_shift.write_u16(a, 1);
    bad_shift.write_u8(Opcode::Const as u8, 1);
    bad_shift.write_u16(s, 1);
    bad_shift.write_u8(Opcode::Shl as u8, 1);
    bad_shift.write_u8(Opcode::Halt as u8, 1);

    let mut vm = KomaVm::new();
    assert_eq!(vm.execute_chunk(bad_shift), Err(VmError::InvalidShift(64)));

    // Struct schema requires field "x", instance supplies "y" -> MissingField
    let mut bad_inst = Chunk::new("bad_inst");
    let type_name = bad_inst.add_constant(ConstValue::Str("Point".into())).unwrap();
    let field_x = bad_inst.add_constant(ConstValue::Str("x".into())).unwrap();
    let field_y = bad_inst.add_constant(ConstValue::Str("y".into())).unwrap();
    let int_ty = bad_inst.add_constant(ConstValue::Type(Type::Int)).unwrap();
    let val_10 = bad_inst.add_constant(ConstValue::Int(10)).unwrap();

    bad_inst.write_u8(Opcode::Const as u8, 1);
    bad_inst.write_u16(type_name, 1);
    bad_inst.write_u8(Opcode::Const as u8, 1);
    bad_inst.write_u16(field_x, 1);
    bad_inst.write_u8(Opcode::Const as u8, 1);
    bad_inst.write_u16(int_ty, 1);
    bad_inst.write_u8(Opcode::MakeStruct as u8, 1);
    bad_inst.write_u16(1, 1);

    // Duplicate struct schema ref on stack for MakeInstance
    bad_inst.write_u8(Opcode::Dup as u8, 2);
    bad_inst.write_u8(Opcode::Const as u8, 2);
    bad_inst.write_u16(field_y, 2);
    bad_inst.write_u8(Opcode::Const as u8, 2);
    bad_inst.write_u16(val_10, 2);
    bad_inst.write_u8(Opcode::MakeInstance as u8, 2);
    bad_inst.write_u16(1, 2);
    bad_inst.write_u8(Opcode::Halt as u8, 2);

    let mut vm2 = KomaVm::new();
    assert_eq!(
        vm2.execute_chunk(bad_inst),
        Err(VmError::MissingField("x".into()))
    );
}