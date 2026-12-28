use koma::debug::{assemble_chunk, disassemble_chunk};
use koma::runtime::Value;
use koma::vm::KomaVm;

#[test]
fn assembles_kasm_and_roundtrips_disassembly() {
    let source = include_str!("../examples/add.kasm");

    let chunk = assemble_chunk(source).unwrap();
    let asm = disassemble_chunk(&chunk);
    let mut reassembled = assemble_chunk(&asm).unwrap();
    reassembled.constants = chunk.constants.clone();

    assert_eq!(reassembled.code, chunk.code);

    let mut vm = KomaVm::new();
    // Expected result of executing the chunk is the integer 42
    assert_eq!(vm.execute_chunk(reassembled).unwrap(), Value::Int(42));
}