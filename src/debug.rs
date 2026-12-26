//! Provides utilities for disassembling and assembling Koma bytecode chunks into and from human-readable `.kasm` text.
//! The disassembler converts a [`Chunk`] into a human-readable `.kasm` text format, while the assembler converts `.kasm` text back into a [`Chunk`].
//!
//! # Supported `.kasm` Syntax
//! - `.chunk "name"` to name the resulting chunk.
//! - `.const Int 42`, `.const Float 3.14`, `.const Bool true`, `.const Str "hi"`, `.const Unit`
//!   to populate the constant pool in order.
//! - Disassembler lines such as `0000  ; line 1  Const 0` or `0003  ; line 1  Add`.
//! - Hand-written instruction lines such as `Const 0` or `Add` (with optional trailing `;` comments).
//! - Raw byte directives such as `.byte 0xFF`.

use crate::bytecode::Chunk;
use crate::bytecode::Opcode;
use crate::runtime::ConstValue;

/// Formats a [`Chunk`] into `.kasm` assembly text.
pub fn disassemble_chunk(chunk: &Chunk) -> String {
    let mut out = String::new();
    out.push_str(&format!(".chunk \"{}\"\n", chunk.name));

    let mut offset = 0usize;
    while offset < chunk.code.len() {
        let line = chunk.lines.get(offset).copied().unwrap_or(0);
        let raw = chunk.code[offset];
        let Some(op) = Opcode::from_u8(raw) else {
            out.push_str(&format!(
                "  {offset:04}  ; line {line}  .byte 0x{raw:02X}\n"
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
            | Opcode::LoadCapture
            | Opcode::StoreCapture
            | Opcode::Jump
            | Opcode::JumpIfFalse
            | Opcode::MatchTag
            | Opcode::Call => {
                if let Some(operand) = chunk.read_u16(offset + 1) {
                    out.push_str(&format!(
                        "  {offset:04}  ; line {line}  {op:?} {operand}\n"
                    ));
                    offset += 3;
                } else {
                    out.push_str(&format!(
                        "  {offset:04}  ; line {line}  {op:?} <TRUNCATED>\n"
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
                out.push_str(&format!("  {offset:04}  ; line {line}  {op:?}\n"));
                offset += 1;
            }
        }
    }

    out
}

/// Assembles `.kasm` source text into a [`Chunk`].
pub fn assemble_chunk(source: &str) -> Result<Chunk, String> {
    let mut chunk = Chunk::new("unnamed");
    let mut current_line = 1usize;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();

        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix(".chunk") {
            let name = parse_quoted_str(rest.trim())
                .map_err(|e| format!("line {line_no}: invalid .chunk name: {e}"))?;
            chunk.name = name;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix(".const") {
            let constant = parse_const(rest.trim())
                .map_err(|e| format!("line {line_no}: invalid .const directive: {e}"))?;
            chunk
                .add_constant(constant)
                .map_err(|e| format!("line {line_no}: {e}"))?;
            continue;
        }

        let (src_line, instr_part) = strip_disasm_prefix(trimmed, current_line);
        current_line = src_line;

        let instr = strip_trailing_comment(instr_part).trim();
        if instr.is_empty() {
            continue;
        }

        if let Some(byte_str) = instr.strip_prefix(".byte") {
            let byte = parse_u8(byte_str.trim())
                .map_err(|e| format!("line {line_no}: invalid .byte value: {e}"))?;
            chunk.write_u8(byte, src_line);
            continue;
        }

        let mut parts = instr.split_whitespace();
        let mnemonic = parts
            .next()
            .ok_or_else(|| format!("line {line_no}: missing instruction mnemonic"))?;
        let operand_str = parts.next();

        if parts.next().is_some() {
            return Err(format!(
                "line {line_no}: unexpected extra token after `{mnemonic}`"
            ));
        }

        let (opcode, takes_u16) = parse_opcode(mnemonic)
            .ok_or_else(|| format!("line {line_no}: unknown opcode `{mnemonic}`"))?;

        if takes_u16 {
            let raw_op = operand_str.ok_or_else(|| {
                format!("line {line_no}: opcode `{mnemonic}` requires a u16 operand")
            })?;
            let operand = parse_u16(raw_op)
                .map_err(|e| format!("line {line_no}: invalid operand for `{mnemonic}`: {e}"))?;
            chunk.write_u8(opcode as u8, src_line);
            chunk.write_u16(operand, src_line);
        } else {
            if operand_str.is_some() {
                return Err(format!(
                    "line {line_no}: opcode `{mnemonic}` does not take an operand"
                ));
            }
            chunk.write_u8(opcode as u8, src_line);
        }
    }

    Ok(chunk)
}

/// Strips an optional disassembler prefix of the form `<offset>  ; line <N>  <instruction>`.
fn strip_disasm_prefix(line: &str, default_line: usize) -> (usize, &str) {
    let after_offset = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if after_offset.len() == line.len() {
        return (default_line, line);
    }

    let rest = after_offset.trim_start();
    let Some(after_comment) = rest.strip_prefix("; line ") else {
        return (default_line, line);
    };

    let digits_end = after_comment
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after_comment.len());
    let (num_str, tail) = after_comment.split_at(digits_end);
    let parsed_line = num_str.parse::<usize>().unwrap_or(default_line);
    (parsed_line, tail.trim_start())
}

/// Strips a `; ...` comment outside of string quotes.
fn strip_trailing_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == ';' {
            return &line[..idx];
        }
    }
    line
}

fn parse_const(spec: &str) -> Result<ConstValue, String> {
    let mut parts = spec.splitn(2, char::is_whitespace);
    let kind = parts.next().ok_or("missing constant kind")?;
    let val_str = parts.next().map(str::trim).unwrap_or("");

    match kind {
        "Int" => {
            let v = val_str
                .parse::<i64>()
                .map_err(|e| format!("invalid Int `{val_str}`: {e}"))?;
            Ok(ConstValue::Int(v))
        }
        "Float" => {
            let v = val_str
                .parse::<f64>()
                .map_err(|e| format!("invalid Float `{val_str}`: {e}"))?;
            Ok(ConstValue::Float(v))
        }
        "Bool" => match val_str {
            "true" => Ok(ConstValue::Bool(true)),
            "false" => Ok(ConstValue::Bool(false)),
            _ => Err(format!("invalid Bool `{val_str}` (expected true or false)")),
        },
        "Str" => Ok(ConstValue::Str(parse_quoted_str(val_str)?)),
        "Unit" => {
            if !val_str.is_empty() {
                return Err(format!("Unit takes no value, got `{val_str}`"));
            }
            Ok(ConstValue::Unit)
        }
        other => Err(format!("unsupported constant kind `{other}`")),
    }
}

fn parse_quoted_str(input: &str) -> Result<String, String> {
    let inner = input
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| format!("expected double-quoted string, got `{input}`"))?;

    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => return Err(format!("unknown escape `\\{other}`")),
                None => return Err("trailing backslash in string literal".to_string()),
            }
        } else {
            out.push(ch);
        }
    }
    Ok(out)
}

fn parse_u8(s: &str) -> Result<u8, String> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else {
        s.parse::<u8>().map_err(|e| e.to_string())
    }
}

fn parse_u16(s: &str) -> Result<u16, String> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else {
        s.parse::<u16>().map_err(|e| e.to_string())
    }
}

/// Maps an opcode mnemonic to `(Opcode, takes_u16_operand)`.
fn parse_opcode(name: &str) -> Option<(Opcode, bool)> {
    match name {
        "Const" => Some((Opcode::Const, true)),
        "Pop" => Some((Opcode::Pop, false)),
        "Dup" => Some((Opcode::Dup, false)),
        "StoreLocal" => Some((Opcode::StoreLocal, true)),
        "LoadLocal" => Some((Opcode::LoadLocal, true)),
        "StoreGlobal" => Some((Opcode::StoreGlobal, true)),
        "LoadGlobal" => Some((Opcode::LoadGlobal, true)),
        "LoadField" => Some((Opcode::LoadField, true)),
        "StoreField" => Some((Opcode::StoreField, true)),
        "Add" => Some((Opcode::Add, false)),
        "Sub" => Some((Opcode::Sub, false)),
        "Mul" => Some((Opcode::Mul, false)),
        "Div" => Some((Opcode::Div, false)),
        "Eq" => Some((Opcode::Eq, false)),
        "Lt" => Some((Opcode::Lt, false)),
        "Not" => Some((Opcode::Not, false)),
        "BitAnd" => Some((Opcode::BitAnd, false)),
        "BitOr" => Some((Opcode::BitOr, false)),
        "BitXor" => Some((Opcode::BitXor, false)),
        "BitNot" => Some((Opcode::BitNot, false)),
        "Shl" => Some((Opcode::Shl, false)),
        "Shr" => Some((Opcode::Shr, false)),
        "MakeFunction" => Some((Opcode::MakeFunction, true)),
        "MakeClosure" => Some((Opcode::MakeClosure, true)),
        "MakeStruct" => Some((Opcode::MakeStruct, true)),
        "MakeEnum" => Some((Opcode::MakeEnum, true)),
        "MakeInstance" => Some((Opcode::MakeInstance, true)),
        "MakeVariant" => Some((Opcode::MakeVariant, true)),
        "MakeModule" => Some((Opcode::MakeModule, true)),
        "GetVariantField" => Some((Opcode::GetVariantField, true)),
        "TypeOf" => Some((Opcode::TypeOf, false)),
        "LoadCapture" => Some((Opcode::LoadCapture, true)),
        "StoreCapture" => Some((Opcode::StoreCapture, true)),
        "Jump" => Some((Opcode::Jump, true)),
        "JumpIfFalse" => Some((Opcode::JumpIfFalse, true)),
        "MatchTag" => Some((Opcode::MatchTag, true)),
        "Call" => Some((Opcode::Call, true)),
        "Return" => Some((Opcode::Return, false)),
        "Halt" => Some((Opcode::Halt, false)),
        _ => None,
    }
}