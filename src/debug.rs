//! Debugging utilities for Koma bytecode chunks.
//! Disassembler emitting human-readable `.kasm` assembly for Koma [`Chunk`]s.
//! Assembler parsing human-readable `.kasm` text back into a Koma [`Chunk`].
//!
//! Supported syntax:
//! - `.chunk "name"` to name the resulting chunk.
//! - `.const Int <i64>`, `.const Uint <u64>`, `.const Float <f64>`, `.const Bool <true|false>`,
//!   `.const Str "<text>"`, `.const Unit`, `.const Type <TypeExpr>`, and
//!   `.const Function <arity> "<name>" [params: Type,...] -> <ReturnType> ... .endfn`.
//! - Inline `.fn <arity> "<name>" [params: Type,...] -> <ReturnType> ... .endfn` blocks
//!   that append a `ConstValue::Function` entry to the current chunk's constant pool.
//! - Disassembler lines such as `0000  ; line 1  Const 0` or `0003  ; line 1  Add`.
//! - Hand-written instruction lines such as `Const 0` or `Add` (with optional `;` comments).
//! - Raw byte directives such as `.byte 0xFF`.

use std::collections::BTreeMap;

use crate::bytecode::Chunk;
use crate::bytecode::Opcode;
use crate::runtime::{CallableType, ConstValue, EnumType, Function, StructType, Type};

/// Formats a [`Chunk`] into `.kasm` assembly text including its constant pool and instructions.
pub fn disassemble_chunk(chunk: &Chunk) -> String {
    let mut out = String::new();
    out.push_str(&format!(".chunk \"{}\"\n", escape_str(&chunk.name)));

    for (idx, constant) in chunk.constants.iter().enumerate() {
        out.push_str(&format!("; const[{idx}]\n"));
        out.push_str(&format_const_directive(constant));
    }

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

fn format_const_directive(constant: &ConstValue) -> String {
    match constant {
        ConstValue::Int(i) => format!(".const Int {i}\n"),
        ConstValue::Uint(u) => format!(".const Uint {u}\n"),
        ConstValue::Float(f) => format!(".const Float {f}\n"),
        ConstValue::Bool(b) => format!(".const Bool {b}\n"),
        ConstValue::Str(s) => format!(".const Str \"{}\"\n", escape_str(s)),
        ConstValue::Unit => ".const Unit\n".to_string(),
        ConstValue::Type(ty) => format!(".const Type {}\n", format_type(ty)),
        ConstValue::Function(func) => {
            let params = func
                .signature
                .param_types
                .iter()
                .map(format_type)
                .collect::<Vec<_>>()
                .join(", ");
            let ret = format_type(&func.signature.return_type);
            let mut s = format!(
                ".fn {} \"{}\" params: {} -> {}\n",
                func.arity,
                escape_str(&func.chunk.name),
                params,
                ret
            );
            s.push_str(&disassemble_chunk(&func.chunk));
            s.push_str(".endfn\n");
            s
        }
    }
}

fn format_type(ty: &Type) -> String {
    match ty {
        Type::Int => "Int".to_string(),
        Type::Uint => "Uint".to_string(),
        Type::Float => "Float".to_string(),
        Type::Bool => "Bool".to_string(),
        Type::Str => "Str".to_string(),
        Type::Unit => "Unit".to_string(),
        Type::Module => "Module".to_string(),
        Type::Type => "Type".to_string(),
        Type::Struct(st) => format!("Struct {}", format_struct_type(st)),
        Type::Enum(et) => format!("Enum {}", format_enum_type(et)),
        Type::Callable(sig) => {
            let params = sig
                .param_types
                .iter()
                .map(format_type)
                .collect::<Vec<_>>()
                .join(", ");
            let ret = format_type(&sig.return_type);
            format!("Callable({}; [{}]) -> {}", sig.arity, params, ret)
        }
    }
}

fn format_struct_type(st: &StructType) -> String {
    let fields = st
        .fields
        .iter()
        .map(|(k, v)| format!("{k}: {}", format_type(v)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{ {fields} }}")
}

fn format_enum_type(et: &EnumType) -> String {
    let variants = et
        .variants
        .iter()
        .map(|(tag, st)| {
            if st.fields.is_empty() {
                tag.clone()
            } else {
                format!("{tag} {}", format_struct_type(st))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{ {variants} }}")
}

fn escape_str(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// Assembles `.kasm` source text into a [`Chunk`].
pub fn assemble_chunk(source: &str) -> Result<Chunk, String> {
    let lines: Vec<&str> = source.lines().collect();
    let (chunk, next_idx) = assemble_chunk_from_lines(&lines, 0, None, "unnamed")?;
    if next_idx < lines.len() {
        return Err(format!(
            "line {}: unexpected `.endfn` outside of a function block",
            next_idx + 1
        ));
    }
    Ok(chunk)
}

fn assemble_chunk_from_lines(
    lines: &[&str],
    start_idx: usize,
    stop_at_endfn: Option<usize>,
    default_name: &str,
) -> Result<(Chunk, usize), String> {
    let mut chunk = Chunk::new(default_name);
    let mut current_line = 1usize;
    let mut idx = start_idx;

    while idx < lines.len() {
        let line_no = idx + 1;
        let trimmed = lines[idx].trim();

        if trimmed == ".endfn" {
            if let Some(_) = stop_at_endfn {
                return Ok((chunk, idx + 1));
            }
            return Err(format!(
                "line {line_no}: unexpected `.endfn` without matching `.fn`"
            ));
        }

        if trimmed.is_empty() || trimmed.starts_with(';') {
            idx += 1;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix(".chunk") {
            let name = parse_quoted_str(rest.trim())
                .map_err(|e| format!("line {line_no}: invalid .chunk name: {e}"))?;
            chunk.name = name;
            idx += 1;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix(".fn") {
            let (func, end_idx) = parse_fn_block(lines, idx + 1, rest.trim())
                .map_err(|e| format!("line {line_no}: invalid .fn block: {e}"))?;
            chunk
                .add_constant(ConstValue::Function(func))
                .map_err(|e| format!("line {line_no}: {e}"))?;
            idx = end_idx;
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix(".const") {
            let spec = rest.trim();
            if let Some(fn_sig) = spec.strip_prefix("Function") {
                let (func, end_idx) = parse_fn_block(lines, idx + 1, fn_sig.trim())
                    .map_err(|e| format!("line {line_no}: invalid .const Function: {e}"))?;
                chunk
                    .add_constant(ConstValue::Function(func))
                    .map_err(|e| format!("line {line_no}: {e}"))?;
                idx = end_idx;
                continue;
            }

            let constant = parse_const(spec)
                .map_err(|e| format!("line {line_no}: invalid .const directive: {e}"))?;
            chunk
                .add_constant(constant)
                .map_err(|e| format!("line {line_no}: {e}"))?;
            idx += 1;
            continue;
        }

        let (src_line, instr_part) = strip_disasm_prefix(trimmed, current_line);
        current_line = src_line;

        let instr = strip_trailing_comment(instr_part).trim();
        if instr.is_empty() {
            idx += 1;
            continue;
        }

        if let Some(byte_str) = instr.strip_prefix(".byte") {
            let byte = parse_u8(byte_str.trim())
                .map_err(|e| format!("line {line_no}: invalid .byte value: {e}"))?;
            chunk.write_u8(byte, src_line);
            idx += 1;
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

        idx += 1;
    }

    if stop_at_endfn.is_some() {
        return Err("unterminated `.fn` block (missing `.endfn`)".to_string());
    }

    Ok((chunk, idx))
}

/// Parses `.fn <arity> "<name>" [params: Type,...] -> <ReturnType>` up to `.endfn`.
fn parse_fn_block(
    lines: &[&str],
    body_start_idx: usize,
    header: &str,
) -> Result<(Function, usize), String> {
    let mut parts = header.splitn(2, char::is_whitespace);
    let arity_str = parts.next().filter(|s| !s.is_empty()).ok_or("missing arity")?;
    let arity = arity_str
        .parse::<usize>()
        .map_err(|e| format!("invalid arity `{arity_str}`: {e}"))?;

    let after_arity = parts.next().map(str::trim).unwrap_or("");
    let (name, rest_sig) = if after_arity.starts_with('"') {
        take_quoted_str(after_arity)?
    } else {
        ("anonymous".to_string(), after_arity)
    };

    let signature = parse_fn_signature(arity, rest_sig.trim())?;
    let (mut body_chunk, next_idx) =
        assemble_chunk_from_lines(lines, body_start_idx, Some(body_start_idx), &name)?;
    body_chunk.name = name;

    Ok((
        Function {
            arity,
            chunk: body_chunk,
            signature,
        },
        next_idx,
    ))
}

fn parse_fn_signature(arity: usize, sig_str: &str) -> Result<CallableType, String> {
    if sig_str.is_empty() {
        return Ok(CallableType {
            arity,
            param_types: Vec::new(),
            return_type: Box::new(Type::Unit),
        });
    }

    let (params_part, ret_part) = if let Some((lhs, rhs)) = sig_str.split_once("->") {
        (lhs.trim(), Some(rhs.trim()))
    } else {
        (sig_str, None)
    };

    let mut param_types = Vec::new();
    if !params_part.is_empty() {
        let params_clean = params_part
            .strip_prefix("params:")
            .map(str::trim)
            .unwrap_or(params_part);
        if !params_clean.is_empty() {
            for raw_ty in split_top_level(params_clean, ',')? {
                let t = raw_ty.trim();
                if !t.is_empty() {
                    param_types.push(parse_type(t)?);
                }
            }
        }
    }

    let return_type = match ret_part {
        Some(r) if !r.is_empty() => Box::new(parse_type(r)?),
        _ => Box::new(Type::Unit),
    };

    Ok(CallableType {
        arity,
        param_types,
        return_type,
    })
}

/// Parses a [`Type`] expression:
/// - Primitives / built-ins: `Int`, `Uint`, `Float`, `Bool`, `Str`, `Unit`, `Module`, `Type`
/// - `Struct { field: Type, ... }`
/// - `Enum { Variant { field: Type, ... }, ... }`
/// - `Callable(arity; [ParamTypes...]) -> ReturnType`
pub fn parse_type(input: &str) -> Result<Type, String> {
    let s = input.trim();
    match s {
        "Int" => return Ok(Type::Int),
        "Uint" => return Ok(Type::Uint),
        "Float" => return Ok(Type::Float),
        "Bool" => return Ok(Type::Bool),
        "Str" => return Ok(Type::Str),
        "Unit" => return Ok(Type::Unit),
        "Module" => return Ok(Type::Module),
        "Type" => return Ok(Type::Type),
        _ => {}
    }

    if let Some(rest) = s.strip_prefix("Struct") {
        let inner = extract_braced_body(rest.trim())?;
        let mut fields = BTreeMap::new();
        if !inner.trim().is_empty() {
            for entry in split_top_level(inner, ',')? {
                let (k, v) = entry
                    .split_once(':')
                    .ok_or_else(|| format!("invalid struct field `{entry}` (expected `name: Type`)"))?;
                fields.insert(k.trim().to_string(), parse_type(v.trim())?);
            }
        }
        return Ok(Type::Struct(StructType { fields }));
    }

    if let Some(rest) = s.strip_prefix("Enum") {
        let inner = extract_braced_body(rest.trim())?;
        let mut variants = BTreeMap::new();
        if !inner.trim().is_empty() {
            for entry in split_top_level(inner, ',')? {
                let e = entry.trim();
                if let Some((tag_part, brace_part)) = e.split_once('{') {
                    let tag = tag_part.trim().to_string();
                    let payload_inner = brace_part
                        .strip_suffix('}')
                        .ok_or_else(|| format!("unclosed payload braces in variant `{e}`"))?;
                    let mut fields = BTreeMap::new();
                    if !payload_inner.trim().is_empty() {
                        for f in split_top_level(payload_inner, ',')? {
                            let (fk, ft) = f.split_once(':').ok_or_else(|| {
                                format!("invalid variant field `{f}` (expected `name: Type`)")
                            })?;
                            fields.insert(fk.trim().to_string(), parse_type(ft.trim())?);
                        }
                    }
                    variants.insert(tag, StructType { fields });
                } else {
                    variants.insert(
                        e.to_string(),
                        StructType {
                            fields: BTreeMap::new(),
                        },
                    );
                }
            }
        }
        return Ok(Type::Enum(EnumType { variants }));
    }

    if let Some(rest) = s.strip_prefix("Callable") {
        let rest = rest.trim();
        let inner = rest
            .strip_prefix('(')
            .ok_or_else(|| format!("invalid Callable type `{s}`"))?;
        let close_idx = find_matching_delim(inner, '(', ')')?;
        let inside = &inner[..close_idx];
        let after_paren = inner[close_idx + 1..].trim();

        let (arity_str, params_str) = inside
            .split_once(';')
            .ok_or_else(|| format!("Callable requires `arity; [params]` inside `(...)`, got `{inside}`"))?;
        let arity = arity_str
            .trim()
            .parse::<usize>()
            .map_err(|e| format!("invalid Callable arity `{arity_str}`: {e}"))?;

        let params_trimmed = params_str.trim();
        let params_bracket_inner = params_trimmed
            .strip_prefix('[')
            .and_then(|p| p.strip_suffix(']'))
            .ok_or_else(|| format!("Callable params must be in `[...]`, got `{params_trimmed}`"))?;

        let mut param_types = Vec::new();
        if !params_bracket_inner.trim().is_empty() {
            for pt in split_top_level(params_bracket_inner, ',')? {
                param_types.push(parse_type(pt.trim())?);
            }
        }

        let ret_str = after_paren
            .strip_prefix("->")
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .ok_or_else(|| format!("Callable requires `-> ReturnType`, got `{s}`"))?;

        return Ok(Type::Callable(CallableType {
            arity,
            param_types,
            return_type: Box::new(parse_type(ret_str)?),
        }));
    }

    Err(format!("unknown type expression `{s}`"))
}

fn extract_braced_body(s: &str) -> Result<&str, String> {
    let inner = s
        .strip_prefix('{')
        .ok_or_else(|| format!("expected `{{...}}`, got `{s}`"))?;
    let end = find_matching_delim(inner, '{', '}')?;
    if !inner[end + 1..].trim().is_empty() {
        return Err(format!("trailing tokens after `}}` in `{s}`"));
    }
    Ok(&inner[..end])
}

fn find_matching_delim(s: &str, open: char, close: char) -> Result<usize, String> {
    let mut depth = 1usize;
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        if ch == '"' {
            in_quotes = true;
        } else if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Ok(idx);
            }
        }
    }
    Err(format!("unclosed delimiter `{open}`"))
}

fn split_top_level(s: &str, sep: char) -> Result<Vec<&str>, String> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut brace_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut in_quotes = false;
    let mut escaped = false;

    for (idx, ch) in s.char_indices() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_quotes = false;
            }
            continue;
        }
        match ch {
            '"' => in_quotes = true,
            '{' => brace_depth += 1,
            '}' => brace_depth = brace_depth.saturating_sub(1),
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            c if c == sep && brace_depth == 0 && paren_depth == 0 && bracket_depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    Ok(parts)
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
        "Uint" => {
            let v = val_str
                .parse::<u64>()
                .map_err(|e| format!("invalid Uint `{val_str}`: {e}"))?;
            Ok(ConstValue::Uint(v))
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
        "Type" => Ok(ConstValue::Type(parse_type(val_str)?)),
        other => Err(format!("unsupported constant kind `{other}`")),
    }
}

fn take_quoted_str(input: &str) -> Result<(String, &str), String> {
    let after_open = input
        .strip_prefix('"')
        .ok_or_else(|| format!("expected opening `\"` in `{input}`"))?;
    let mut out = String::new();
    let mut escaped = false;
    let mut chars = after_open.char_indices();

    while let Some((idx, ch)) = chars.next() {
        if escaped {
            match ch {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                other => return Err(format!("unknown escape `\\{other}`")),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            let rest = &after_open[idx + ch.len_utf8()..];
            return Ok((out, rest));
        } else {
            out.push(ch);
        }
    }

    Err("unterminated double-quoted string literal".to_string())
}

fn parse_quoted_str(input: &str) -> Result<String, String> {
    let (s, rest) = take_quoted_str(input)?;
    if !rest.trim().is_empty() {
        return Err(format!("unexpected trailing text after string literal: `{rest}`"));
    }
    Ok(s)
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
