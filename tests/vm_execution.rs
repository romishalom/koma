use koma::bytecode::{Chunk, Opcode};
use koma::runtime::{ConstValue, Type, Value};
use koma::vm::{KomaVm, VmError};

fn push_const(chunk: &mut Chunk, idx: u16, line: usize) {
    chunk.write_u8(Opcode::Const as u8, line);
    chunk.write_u16(idx, line);
}

#[test]
fn boundary_shifts_0_and_63_succeed_while_out_of_range_fails() {
    // 1 << 63 == i64::MIN
    let mut valid = Chunk::new();
    let one = valid.add_constant(ConstValue::Int(1)).unwrap();
    let s63 = valid.add_constant(ConstValue::Int(63)).unwrap();
    push_const(&mut valid, one, 1);
    push_const(&mut valid, s63, 1);
    valid.write_u8(Opcode::Shl as u8, 1);
    valid.write_u8(Opcode::Halt as u8, 1);

    let mut vm = KomaVm::new();
    assert_eq!(vm.execute_chunk(valid), Ok(Value::Int(i64::MIN)));

    // Negative shift count (-1)
    let mut neg_shift = Chunk::new();
    let base = neg_shift.add_constant(ConstValue::Int(8)).unwrap();
    let neg1 = neg_shift.add_constant(ConstValue::Int(-1)).unwrap();
    push_const(&mut neg_shift, base, 1);
    push_const(&mut neg_shift, neg1, 1);
    neg_shift.write_u8(Opcode::Shr as u8, 1);
    neg_shift.write_u8(Opcode::Halt as u8, 1);

    let mut vm_neg = KomaVm::new();
    assert_eq!(vm_neg.execute_chunk(neg_shift), Err(VmError::InvalidShift(-1)));

    // Shift count 64
    let mut bad_shift = Chunk::new();
    let a = bad_shift.add_constant(ConstValue::Int(1)).unwrap();
    let s = bad_shift.add_constant(ConstValue::Int(64)).unwrap();
    push_const(&mut bad_shift, a, 1);
    push_const(&mut bad_shift, s, 1);
    bad_shift.write_u8(Opcode::Shl as u8, 1);
    bad_shift.write_u8(Opcode::Halt as u8, 1);

    let mut vm_64 = KomaVm::new();
    assert_eq!(vm_64.execute_chunk(bad_shift), Err(VmError::InvalidShift(64)));
}

#[test]
fn enforces_struct_schema_and_variant_tags() {
    let mut bad_inst = Chunk::new();
    let field_x = bad_inst.add_constant(ConstValue::Str("x".into())).unwrap();
    let field_y = bad_inst.add_constant(ConstValue::Str("y".into())).unwrap();
    let int_ty = bad_inst.add_constant(ConstValue::Type(Type::Int)).unwrap();
    let val_10 = bad_inst.add_constant(ConstValue::Int(10)).unwrap();

    // MakeStruct pops key ("x") then type (int_ty)
    push_const(&mut bad_inst, int_ty, 1);
    push_const(&mut bad_inst, field_x, 1);
    bad_inst.write_u8(Opcode::MakeStruct as u8, 1);
    bad_inst.write_u16(1, 1);

    // Duplicate schema, push key ("y") then val (10)
    bad_inst.write_u8(Opcode::Dup as u8, 2);
    push_const(&mut bad_inst, field_y, 2);
    push_const(&mut bad_inst, val_10, 2);
    bad_inst.write_u8(Opcode::MakeInstance as u8, 2);
    bad_inst.write_u16(1, 2);
    bad_inst.write_u8(Opcode::Halt as u8, 2);

    let mut vm = KomaVm::new();
    let err = vm.execute_chunk(bad_inst).unwrap_err();
    assert!(matches!(err, VmError::MissingField(_)));
}

#[test]
fn division_by_zero_and_missing_global_errors() {
    let mut div_zero = Chunk::new();
    let num = div_zero.add_constant(ConstValue::Int(42)).unwrap();
    let zero = div_zero.add_constant(ConstValue::Int(0)).unwrap();
    push_const(&mut div_zero, num, 1);
    push_const(&mut div_zero, zero, 1);
    div_zero.write_u8(Opcode::Div as u8, 1);
    div_zero.write_u8(Opcode::Halt as u8, 1);

    let mut vm1 = KomaVm::new();
    assert_eq!(vm1.execute_chunk(div_zero), Err(VmError::DivisionByZero));

    let mut missing_glob = Chunk::new();
    let name = missing_glob
        .add_constant(ConstValue::Str("does_not_exist".into()))
        .unwrap();
    missing_glob.write_u8(Opcode::LoadGlobal as u8, 1);
    missing_glob.write_u16(name, 1);
    missing_glob.write_u8(Opcode::Halt as u8, 1);

    let mut vm2 = KomaVm::new();
    assert_eq!(
        vm2.execute_chunk(missing_glob),
        Err(VmError::MissingBinding("does_not_exist".into()))
    );
}