//! Human-readable disassembler for Koma [`Chunk`] bytecode streams.

use crate::bytecode::Chunk;
use crate::bytecode::Opcode;

/// Formats a [`Chunk`] into a readable instruction listing.
pub fn disassemble_chunk(chunk: &Chunk) -> String {
    let mut out = String::new();
    out.push_str(&format!("== {} ==\n", chunk.name));

    let mut offset = 0usize;
    while offset < chunk.code.len() {
        let line = chunk.lines.get(offset).copied().unwrap_or(0);
        let raw = chunk.code[offset];
        let Some(op) = Opcode::from_u8(raw) else {
            out.push_str(&format!(
                "{offset:04}  line {line:4}  <UNKNOWN 0x{raw:02X}>\n"
            ));
            offset += 1;
            continue;
        };

        match op {
            Opcode::Const
            | Opcode::StoreLocal
            | Opcode::LoadLocal
            | Opcode::StoreGlobal
            | Opcode::LoadGlobal
            | Opcode::LoadField
            | Opcode::StoreField
            | Opcode::MakeFunction
            | Opcode::MakeClosure
            | Opcode::MakeStruct
            | Opcode::MakeEnum
            | Opcode::MakeInstance
            | Opcode::MakeVariant
            | Opcode::MakeModule
            | Opcode::GetVariantField
            | Opcode::Jump
            | Opcode::JumpIfFalse
            | Opcode::MatchTag
            | Opcode::Call => {
                if let Some(operand) = chunk.read_u16(offset + 1) {
                    out.push_str(&format!(
                        "{offset:04}  line {line:4}  {op:?} {operand}\n"
                    ));
                    offset += 3;
                } else {
                    out.push_str(&format!(
                        "{offset:04}  line {line:4}  {op:?} <TRUNCATED>\n"
                    ));
                    break;
                }
            }
            Opcode::Pop
            | Opcode::Dup
            | Opcode::Add
            | Opcode::Sub
            | Opcode::Mul
            | Opcode::Div
            | Opcode::Eq
            | Opcode::Lt
            | Opcode::Not
            | Opcode::BitAnd
            | Opcode::BitOr
            | Opcode::BitXor
            | Opcode::BitNot
            | Opcode::Shl
            | Opcode::Shr
            | Opcode::TypeOf
            | Opcode::Return
            | Opcode::Halt => {
                out.push_str(&format!("{offset:04}  line {line:4}  {op:?}\n"));
                offset += 1;
            }
        }
    }

    out
}