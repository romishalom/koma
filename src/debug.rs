//! Debugging utilities for Koma bytecode chunks.
//! Disassembler emitting human-readable `.kasm` assembly for Koma [`Chunk`]s.
//! Assembler parsing human-readable `.kasm` text back into a Koma [`Chunk`].
//! The `.kasm` file format follows the [`KASM-SPEC.md`](https://github.com/romishalom/koma/blob/main/KASM-SPEC.md) syntax specification.
use std::collections::BTreeMap;
use std::collections::HashMap;

use crate::bytecode::{Chunk, Opcode, MAGIC, VERSION};
use crate::runtime::{
    CallableType, ConstValue, EnumType, Function, Module, StructType, Type,
};

/// Assembles a `.kasm` source string (`chunk { ... }`) into a [`Chunk`].
pub fn assemble_chunk(source: &str) -> Result<Chunk, String> {
    let tokens = tokenize(source)?;
    let mut parser = Parser::new(&tokens);
    let chunk = parser.parse_chunk_document()?;
    parser.expect_eof()?;
    Ok(chunk)
}

/// Parses a `.kasm` type expression.
pub fn parse_type(input: &str) -> Result<Type, String> {
    let tokens = tokenize(input)?;
    let mut parser = Parser::new(&tokens);
    let ty = parser.parse_type_expr()?;
    parser.expect_eof()?;
    Ok(ty)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Colon,
    Comma,
    Arrow,
    At,
    Ident(String),
    Str(String),
    Number(String),
}

fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        let ch = input[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();

        if ch.is_whitespace() {
            i += ch_len;
            continue;
        }

        if ch == ';' || input[i..].starts_with("//") {
            while i < bytes.len() && &input[i..i + 1] != "\n" {
                i += 1;
            }
            continue;
        }

        if input[i..].starts_with("->") {
            tokens.push(Token::Arrow);
            i += 2;
            continue;
        }

        match ch {
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            '{' => {
                tokens.push(Token::LBrace);
                i += 1;
            }
            '}' => {
                tokens.push(Token::RBrace);
                i += 1;
            }
            '[' => {
                tokens.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                tokens.push(Token::RBracket);
                i += 1;
            }
            ':' => {
                tokens.push(Token::Colon);
                i += 1;
            }
            ',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            '@' => {
                tokens.push(Token::At);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    let c = input[i..].chars().next().unwrap();
                    let c_len = c.len_utf8();
                    i += c_len;
                    if c == '"' {
                        closed = true;
                        break;
                    }
                    if c == '\\' {
                        if i >= bytes.len() {
                            return Err("unterminated escape in string literal".to_string());
                        }
                        let esc = input[i..].chars().next().unwrap();
                        i += esc.len_utf8();
                        match esc {
                            '"' => s.push('"'),
                            '\\' => s.push('\\'),
                            'n' => s.push('\n'),
                            'r' => s.push('\r'),
                            't' => s.push('\t'),
                            other => s.push(other),
                        }
                    } else {
                        s.push(c);
                    }
                }
                if !closed {
                    return Err("unterminated string literal".to_string());
                }
                tokens.push(Token::Str(s));
            }
            _ if ch.is_ascii_digit()
                || (ch == '-'
                    && input[i + ch_len..]
                        .chars()
                        .next()
                        .is_some_and(|n| n.is_ascii_digit())) =>
            {
                let start = i;
                if ch == '-' {
                    i += 1;
                }
                if input[i..].starts_with("0x") || input[i..].starts_with("0X") {
                    i += 2;
                    while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                } else {
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i < bytes.len() && bytes[i] == b'.' {
                        let next_is_digit = input[i + 1..]
                            .chars()
                            .next()
                            .is_some_and(|n| n.is_ascii_digit());
                        if next_is_digit {
                            i += 1;
                            while i < bytes.len() && bytes[i].is_ascii_digit() {
                                i += 1;
                            }
                        }
                    }
                    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                        let exp_start = i;
                        i += 1;
                        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                            i += 1;
                        }
                        let digits_start = i;
                        while i < bytes.len() && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        if i == digits_start {
                            i = exp_start;
                        }
                    }
                    if i < bytes.len() && bytes[i] == b'u' {
                        let after_u_is_ident = input[i + 1..]
                            .chars()
                            .next()
                            .is_some_and(|n| n.is_ascii_alphanumeric() || n == '_');
                        if !after_u_is_ident {
                            i += 1;
                        }
                    }
                }
                tokens.push(Token::Number(input[start..i].to_string()));
            }
            _ if ch.is_ascii_alphabetic() || ch == '_' => {
                let start = i;
                while i < bytes.len() {
                    let c = input[i..].chars().next().unwrap();
                    if c.is_ascii_alphanumeric() || c == '_' {
                        i += c.len_utf8();
                    } else {
                        break;
                    }
                }
                tokens.push(Token::Ident(input[start..i].to_string()));
            }
            other => {
                return Err(format!("unexpected character `{other}` in .kasm input"));
            }
        }
    }

    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_second(&self) -> Option<&Token> {
        self.tokens.get(self.pos + 1)
    }

    fn next(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.pos);
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn expect_eof(&self) -> Result<(), String> {
        if self.pos < self.tokens.len() {
            return Err(format!(
                "unexpected trailing token `{:?}` at token {}",
                self.tokens[self.pos], self.pos
            ));
        }
        Ok(())
    }

    fn expect_lparen(&mut self) -> Result<(), String> {
        match self.next() {
            Some(Token::LParen) => Ok(()),
            other => Err(format!("expected `(`, got `{other:?}`")),
        }
    }

    fn expect_rparen(&mut self) -> Result<(), String> {
        match self.next() {
            Some(Token::RParen) => Ok(()),
            other => Err(format!("expected `)`, got `{other:?}`")),
        }
    }

    fn expect_lbrace(&mut self) -> Result<(), String> {
        match self.next() {
            Some(Token::LBrace) => Ok(()),
            other => Err(format!("expected `{{`, got `{other:?}`")),
        }
    }

    fn expect_rbrace(&mut self) -> Result<(), String> {
        match self.next() {
            Some(Token::RBrace) => Ok(()),
            other => Err(format!("expected `}}`, got `{other:?}`")),
        }
    }

    fn expect_lbracket(&mut self) -> Result<(), String> {
        match self.next() {
            Some(Token::LBracket) => Ok(()),
            other => Err(format!("expected `[`, got `{other:?}`")),
        }
    }

    fn expect_colon(&mut self) -> Result<(), String> {
        match self.next() {
            Some(Token::Colon) => Ok(()),
            other => Err(format!("expected `:`, got `{other:?}`")),
        }
    }

    fn expect_str(&mut self) -> Result<String, String> {
        match self.next() {
            Some(Token::Str(s)) => Ok(s.clone()),
            other => Err(format!("expected string literal, got `{other:?}`")),
        }
    }

    fn expect_number(&mut self) -> Result<String, String> {
        match self.next() {
            Some(Token::Number(n)) => Ok(n.clone()),
            other => Err(format!("expected numeric literal, got `{other:?}`")),
        }
    }

    fn parse_chunk_document(&mut self) -> Result<Chunk, String> {
        match self.next() {
            Some(Token::Ident(kw)) if kw == "chunk" => {}
            other => return Err(format!("expected `chunk`, got `{other:?}`")),
        }
        self.expect_lbrace()?;
        let chunk = self.parse_chunk_body()?;
        self.expect_rbrace()?;
        Ok(chunk)
    }

    fn parse_chunk_body(&mut self) -> Result<Chunk, String> {
        let mut chunk = Chunk::new();
        let mut active_line: usize = 1;
        let mut labels: HashMap<String, usize> = HashMap::new();
        let mut fixups: Vec<(usize, String)> = Vec::new();

        while let Some(tok) = self.peek().cloned() {
            match tok {
                Token::RBrace => break,
                Token::Ident(ref name) if matches!(self.peek_second(), Some(Token::Colon)) => {
                    let label_name = name.clone();
                    self.next(); // Ident
                    self.next(); // Colon
                    if labels.contains_key(&label_name) {
                        return Err(format!("duplicate label `{label_name}` in chunk"));
                    }
                    labels.insert(label_name, chunk.code.len());
                }
                Token::Ident(ref kw) if kw == "magic" => {
                    self.next();
                    let m = self.expect_str()?;
                    if m.as_bytes() != MAGIC {
                        return Err(format!(
                            "invalid magic `{m}` (expected `{}`)",
                            std::str::from_utf8(MAGIC).unwrap_or("KOMA")
                        ));
                    }
                }
                Token::Ident(ref kw) if kw == "version" => {
                    self.next();
                    let num = self.expect_number()?;
                    let ver = num
                        .parse::<u16>()
                        .map_err(|e| format!("invalid version `{num}`: {e}"))?;
                    if ver != VERSION {
                        return Err(format!("unsupported version `{ver}` (expected `{VERSION}`)"));
                    }
                }
                Token::Ident(ref kw) if kw == "constants" => {
                    self.next();
                    let consts = self.parse_constants_list()?;
                    for c in consts {
                        chunk.add_constant(c)?;
                    }
                }
                Token::Ident(ref mnemonic) => {
                    self.next();
                    if mnemonic == "BYTE" {
                        let num = self.expect_number()?;
                        let byte = parse_u8(&num)?;
                        let line = self.parse_optional_line(active_line)?;
                        active_line = line;
                        chunk.write_u8(byte, line);
                    } else {
                        let (op, has_operand) = mnemonic_to_opcode(mnemonic)
                            .ok_or_else(|| format!("unknown instruction mnemonic `{mnemonic}`"))?;
                        let operand_bytes: Option<[u8; 2]> = if has_operand {
                            if matches!(op, Opcode::Jump | Opcode::JumpIfFalse)
                                && matches!(self.peek(), Some(Token::Ident(_)))
                            {
                                let label_name = match self.next() {
                                    Some(Token::Ident(name)) => name.clone(),
                                    _ => unreachable!(),
                                };
                                let operand_offset = chunk.code.len() + 1;
                                fixups.push((operand_offset, label_name));
                                Some([0u8, 0u8])
                            } else {
                                let num = self.expect_number()?;
                                Some(parse_u16(&num)?.to_be_bytes())
                            }
                        } else {
                            None
                        };

                        let line = self.parse_optional_line(active_line)?;
                        active_line = line;
                        let byte_len = if has_operand { 3 } else { 1 };
                        for _ in 0..byte_len {
                            chunk.lines.push(line);
                        }
                        chunk.code.push(op as u8);
                        if let Some(op_bytes) = operand_bytes {
                            chunk.code.extend_from_slice(&op_bytes);
                        }
                    }
                }
                other => {
                    return Err(format!("unexpected token `{other:?}` in chunk body"));
                }
            }
        }

        for (operand_offset, label_name) in fixups {
            let target = labels
                .get(&label_name)
                .ok_or_else(|| format!("unresolved label `{label_name}`"))?;
            let target_u16 = u16::try_from(*target).map_err(|_| {
                format!("label `{label_name}` offset {target} exceeds u16::MAX")
            })?;
            let bytes = target_u16.to_be_bytes();
            chunk.code[operand_offset] = bytes[0];
            chunk.code[operand_offset + 1] = bytes[1];
        }

        Ok(chunk)
    }

    fn parse_optional_line(&mut self, default_line: usize) -> Result<usize, String> {
        if matches!(self.peek(), Some(Token::At)) {
            self.next();
            let num = self.expect_number()?;
            num.parse::<usize>()
                .map_err(|e| format!("invalid line number `{num}`: {e}"))
        } else {
            Ok(default_line)
        }
    }

    fn parse_constants_list(&mut self) -> Result<Vec<ConstValue>, String> {
        self.expect_lbracket()?;
        let mut items = Vec::new();
        while let Some(tok) = self.peek() {
            if matches!(tok, Token::RBracket) {
                self.next();
                return Ok(items);
            }
            items.push(self.parse_const_entry()?);
            if matches!(self.peek(), Some(Token::Comma)) {
                self.next();
            } else if !matches!(self.peek(), Some(Token::RBracket)) {
                return Err(format!(
                    "expected `,` or `]` in constants list, got `{:?}`",
                    self.peek()
                ));
            }
        }
        Err("unterminated `constants [` list".to_string())
    }

    fn parse_const_entry(&mut self) -> Result<ConstValue, String> {
        match self.peek().cloned() {
            Some(Token::Str(s)) => {
                self.next();
                Ok(ConstValue::Str(s))
            }
            Some(Token::Number(num)) => {
                self.next();
                parse_numeric_const(&num)
            }
            Some(Token::Ident(kw)) => match kw.as_str() {
                "true" => {
                    self.next();
                    Ok(ConstValue::Bool(true))
                }
                "false" => {
                    self.next();
                    Ok(ConstValue::Bool(false))
                }
                "unit" => {
                    self.next();
                    Ok(ConstValue::Unit)
                }
                "fn" => {
                    self.next();
                    let func = self.parse_fn_const()?;
                    Ok(ConstValue::Function(func))
                }
                "module" => {
                    self.next();
                    let m = self.parse_module_const()?;
                    Ok(ConstValue::Module(m))
                }
                "type" => {
                    self.next();
                    let ty = self.parse_type_expr()?;
                    Ok(ConstValue::Type(ty))
                }
                other => Err(format!("unexpected identifier `{other}` in constant entry")),
            },
            other => Err(format!("unexpected token `{other:?}` in constant entry")),
        }
    }

    fn parse_fn_const(&mut self) -> Result<Function, String> {
        let signature = self.parse_callable_signature()?;
        self.expect_lbrace()?;
        let chunk = self.parse_chunk_body()?;
        self.expect_rbrace()?;
        Ok(Function { signature, chunk })
    }

    fn parse_callable_signature(&mut self) -> Result<CallableType, String> {
        self.expect_lparen()?;
        self.expect_lbracket()?;
        let mut param_types = Vec::new();
        while let Some(tok) = self.peek() {
            if matches!(tok, Token::RBracket) {
                self.next();
                break;
            }
            param_types.push(self.parse_type_expr()?);
            if matches!(self.peek(), Some(Token::Comma)) {
                self.next();
            } else if !matches!(self.peek(), Some(Token::RBracket)) {
                return Err(format!(
                    "expected `,` or `]` in parameter types, got `{:?}`",
                    self.peek()
                ));
            }
        }
        self.expect_rparen()?;
        match self.next() {
            Some(Token::Arrow) => {}
            other => return Err(format!("expected `->` in callable signature, got `{other:?}`")),
        }
        let return_type = Box::new(self.parse_type_expr()?);
        Ok(CallableType {
            param_types,
            return_type,
        })
    }

    fn parse_module_const(&mut self) -> Result<Module, String> {
        self.expect_lbrace()?;
        let mut members = BTreeMap::new();
        while let Some(tok) = self.peek() {
            if matches!(tok, Token::RBrace) {
                self.next();
                return Ok(Module { members });
            }
            let member = self.expect_str()?;
            self.expect_colon()?;
            let val = self.parse_const_entry()?;
            members.insert(member, val);
            if matches!(self.peek(), Some(Token::Comma)) {
                self.next();
            } else if !matches!(self.peek(), Some(Token::RBrace)) {
                return Err(format!(
                    "expected `,` or `}}` in module constant, got `{:?}`",
                    self.peek()
                ));
            }
        }
        Err("unterminated `module {` block".to_string())
    }

    fn parse_type_expr(&mut self) -> Result<Type, String> {
        match self.next() {
            Some(Token::Ident(name)) => match name.as_str() {
                "int" => Ok(Type::Int),
                "uint" => Ok(Type::Uint),
                "float" => Ok(Type::Float),
                "bool" => Ok(Type::Bool),
                "str" => Ok(Type::Str),
                "unit" => Ok(Type::Unit),
                "module" => Ok(Type::Module),
                "type" => Ok(Type::Type),
                "fn" => Ok(Type::Callable(self.parse_callable_signature()?)),
                "struct" => {
                    self.expect_lbrace()?;
                    let mut fields = BTreeMap::new();
                    while let Some(tok) = self.peek() {
                        if matches!(tok, Token::RBrace) {
                            self.next();
                            return Ok(Type::Struct(StructType { fields }));
                        }
                        let field_name = self.expect_str()?;
                        self.expect_colon()?;
                        let field_ty = self.parse_type_expr()?;
                        fields.insert(field_name, field_ty);
                        if matches!(self.peek(), Some(Token::Comma)) {
                            self.next();
                        } else if !matches!(self.peek(), Some(Token::RBrace)) {
                            return Err(format!(
                                "expected `,` or `}}` in struct type, got `{:?}`",
                                self.peek()
                            ));
                        }
                    }
                    Err("unterminated `struct {` block".to_string())
                }
                "enum" => {
                    self.expect_lbrace()?;
                    let mut variants = BTreeMap::new();
                    while let Some(tok) = self.peek() {
                        if matches!(tok, Token::RBrace) {
                            self.next();
                            return Ok(Type::Enum(EnumType { variants }));
                        }
                        let variant_name = self.expect_str()?;
                        self.expect_colon()?;
                        self.expect_lbrace()?;
                        let mut fields = BTreeMap::new();
                        while let Some(ftok) = self.peek() {
                            if matches!(ftok, Token::RBrace) {
                                self.next();
                                break;
                            }
                            let fname = self.expect_str()?;
                            self.expect_colon()?;
                            let fty = self.parse_type_expr()?;
                            fields.insert(fname, fty);
                            if matches!(self.peek(), Some(Token::Comma)) {
                                self.next();
                            } else if !matches!(self.peek(), Some(Token::RBrace)) {
                                return Err(format!(
                                    "expected `,` or `}}` in variant payload, got `{:?}`",
                                    self.peek()
                                ));
                            }
                        }
                        variants.insert(variant_name, StructType { fields });
                        if matches!(self.peek(), Some(Token::Comma)) {
                            self.next();
                        } else if !matches!(self.peek(), Some(Token::RBrace)) {
                            return Err(format!(
                                "expected `,` or `}}` in enum type, got `{:?}`",
                                self.peek()
                            ));
                        }
                    }
                    Err("unterminated `enum {` block".to_string())
                }
                other => Err(format!("unknown type `{other}`")),
            },
            other => Err(format!("expected type expression, got `{other:?}`")),
        }
    }
}

fn parse_numeric_const(raw: &str) -> Result<ConstValue, String> {
    if let Some(u_digits) = raw.strip_suffix('u') {
        let val = u_digits
            .parse::<u64>()
            .map_err(|e| format!("invalid Uint constant `{raw}`: {e}"))?;
        return Ok(ConstValue::Uint(val));
    }

    if raw.contains('.') || raw.contains('e') || raw.contains('E') {
        let val = raw
            .parse::<f64>()
            .map_err(|e| format!("invalid Float constant `{raw}`: {e}"))?;
        return Ok(ConstValue::Float(val));
    }

    let val = raw
        .parse::<i64>()
        .map_err(|e| format!("invalid Int constant `{raw}`: {e}"))?;
    Ok(ConstValue::Int(val))
}

fn parse_u8(raw: &str) -> Result<u8, String> {
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16).map_err(|e| format!("invalid u8 hex `{raw}`: {e}"))
    } else {
        raw.parse::<u8>()
            .map_err(|e| format!("invalid u8 `{raw}`: {e}"))
    }
}

fn parse_u16(raw: &str) -> Result<u16, String> {
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).map_err(|e| format!("invalid u16 hex `{raw}`: {e}"))
    } else {
        raw.parse::<u16>()
            .map_err(|e| format!("invalid u16 `{raw}`: {e}"))
    }
}

fn mnemonic_to_opcode(mnemonic: &str) -> Option<(Opcode, bool)> {
    match mnemonic {
        "CONST" => Some((Opcode::Const, true)),
        "POP" => Some((Opcode::Pop, false)),
        "DUP" => Some((Opcode::Dup, false)),
        "STORE_LOCAL" => Some((Opcode::StoreLocal, true)),
        "LOAD_LOCAL" => Some((Opcode::LoadLocal, true)),
        "STORE_GLOBAL" => Some((Opcode::StoreGlobal, true)),
        "LOAD_GLOBAL" => Some((Opcode::LoadGlobal, true)),
        "LOAD_FIELD" => Some((Opcode::LoadField, true)),
        "STORE_FIELD" => Some((Opcode::StoreField, true)),
        "ADD" => Some((Opcode::Add, false)),
        "SUB" => Some((Opcode::Sub, false)),
        "MUL" => Some((Opcode::Mul, false)),
        "DIV" => Some((Opcode::Div, false)),
        "EQ" => Some((Opcode::Eq, false)),
        "LT" => Some((Opcode::Lt, false)),
        "NOT" => Some((Opcode::Not, false)),
        "BIT_AND" => Some((Opcode::BitAnd, false)),
        "BIT_OR" => Some((Opcode::BitOr, false)),
        "BIT_XOR" => Some((Opcode::BitXor, false)),
        "BIT_NOT" => Some((Opcode::BitNot, false)),
        "SHL" => Some((Opcode::Shl, false)),
        "SHR" => Some((Opcode::Shr, false)),
        "MAKE_FUNCTION" => Some((Opcode::MakeFunction, true)),
        "MAKE_CLOSURE" => Some((Opcode::MakeClosure, true)),
        "MAKE_STRUCT" => Some((Opcode::MakeStruct, true)),
        "MAKE_ENUM" => Some((Opcode::MakeEnum, true)),
        "MAKE_INSTANCE" => Some((Opcode::MakeInstance, true)),
        "MAKE_VARIANT" => Some((Opcode::MakeVariant, true)),
        "MAKE_MODULE" => Some((Opcode::MakeModule, true)),
        "GET_VARIANT_FIELD" => Some((Opcode::GetVariantField, true)),
        "TYPE_OF" => Some((Opcode::TypeOf, false)),
        "LOAD_CAPTURE" => Some((Opcode::LoadCapture, true)),
        "STORE_CAPTURE" => Some((Opcode::StoreCapture, true)),
        "JUMP" => Some((Opcode::Jump, true)),
        "JUMP_IF_FALSE" => Some((Opcode::JumpIfFalse, true)),
        "MATCH_TAG" => Some((Opcode::MatchTag, true)),
        "CALL" => Some((Opcode::Call, true)),
        "RETURN" => Some((Opcode::Return, false)),
        "HALT" => Some((Opcode::Halt, false)),
        _ => None,
    }
}
/// Formats a [`Chunk`] into a `.kasm` `chunk { ... }` block.
pub fn disassemble_chunk(chunk: &Chunk) -> String {
    let mut out = String::from("chunk {\n");

    let mut offset = 0usize;
    let mut prev_line: Option<usize> = None;

    while offset < chunk.code.len() {
        let line = chunk.lines.get(offset).copied().unwrap_or(1);
        let line_suffix = if prev_line == Some(line) {
            String::new()
        } else {
            prev_line = Some(line);
            format!(" @{line}")
        };

        let raw = chunk.code[offset];
        let Some(op) = Opcode::from_u8(raw) else {
            out.push_str(&format!("  BYTE {raw}{line_suffix}\n"));
            offset += 1;
            continue;
        };

        let mnemonic = opcode_to_mnemonic(op);
        if opcode_has_u16_operand(op) {
            if let Some(operand) = chunk.read_u16(offset + 1) {
                out.push_str(&format!("  {mnemonic} {operand}{line_suffix}\n"));
                offset += 3;
            } else {
                out.push_str(&format!("  BYTE {raw}{line_suffix}\n"));
                offset += 1;
            }
        } else {
            out.push_str(&format!("  {mnemonic}{line_suffix}\n"));
            offset += 1;
        }
    }

    if !chunk.constants.is_empty() {
        out.push_str("\n  constants [\n");
        let last_idx = chunk.constants.len() - 1;
        for (idx, constant) in chunk.constants.iter().enumerate() {
            let formatted = format_const_entry(constant, 4);
            let comma = if idx < last_idx { "," } else { "" };
            out.push_str(&format!("{formatted}{comma}\n"));
        }
        out.push_str("  ]\n");
    }

    out.push_str("}\n");
    out
}

fn format_const_entry(constant: &ConstValue, indent: usize) -> String {
    let pad = " ".repeat(indent);
    match constant {
        ConstValue::Int(i) => format!("{pad}{i}"),
        ConstValue::Uint(u) => format!("{pad}{u}u"),
        ConstValue::Float(f) => format!("{pad}{}", format_float(*f)),
        ConstValue::Bool(b) => format!("{pad}{b}"),
        ConstValue::Str(s) => format!("{pad}\"{}\"", escape_str(s)),
        ConstValue::Unit => format!("{pad}unit"),
        ConstValue::Type(ty) => format!("{pad}type {}", format_type(ty)),
        ConstValue::Function(func) => {
            let params = func
                .signature
                .param_types
                .iter()
                .map(format_type)
                .collect::<Vec<_>>()
                .join(", ");
            let ret = format_type(&func.signature.return_type);
            let inner = indent_lines(&disassemble_chunk(&func.chunk), indent);
            format!("{pad}fn ([{params}]) -> {ret} {{\n{inner}{pad}}}")
        }
        ConstValue::Module(m) => format_module_const(m, indent),
    }
}

fn format_module_const(m: &Module, indent: usize) -> String {
    let pad = " ".repeat(indent);
    if m.members.is_empty() {
        return format!("{pad}module {{}}");
    }
    let inner_pad = " ".repeat(indent + 2);
    let mut out = format!("{pad}module {{\n");
    let entries: Vec<_> = m.members.iter().collect();
    let last = entries.len() - 1;
    for (idx, (k, v)) in entries.into_iter().enumerate() {
        let val_str = format_const_entry(v, indent + 4).trim_start().to_string();
        let comma = if idx < last { "," } else { "" };
        out.push_str(&format!(
            "{inner_pad}\"{}\": {val_str}{comma}\n",
            escape_str(k)
        ));
    }
    out.push_str(&format!("{pad}}}"));
    out
}

fn format_type(ty: &Type) -> String {
    match ty {
        Type::Int => "int".to_string(),
        Type::Uint => "uint".to_string(),
        Type::Float => "float".to_string(),
        Type::Bool => "bool".to_string(),
        Type::Str => "str".to_string(),
        Type::Unit => "unit".to_string(),
        Type::Module => "module".to_string(),
        Type::Type => "type".to_string(),
        Type::Callable(sig) => {
            let params = sig
                .param_types
                .iter()
                .map(format_type)
                .collect::<Vec<_>>()
                .join(", ");
            let ret = format_type(&sig.return_type);
            format!("fn ([{params}]) -> {ret}")
        }
        Type::Struct(st) => format_struct_type(st),
        Type::Enum(et) => format_enum_type(et),
    }
}

fn format_struct_type(st: &StructType) -> String {
    let fields = st
        .fields
        .iter()
        .map(|(k, v)| format!("\"{}\": {}", escape_str(k), format_type(v)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("struct {{ {fields} }}")
}

fn format_enum_type(et: &EnumType) -> String {
    let variants = et
        .variants
        .iter()
        .map(|(tag, st)| format!("\"{}\": {}", escape_str(tag), format_struct_type(st)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("enum {{ {variants} }}")
}

fn format_float(f: f64) -> String {
    let s = f.to_string();
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

fn indent_lines(block: &str, indent: usize) -> String {
    let lines: Vec<&str> = block.lines().collect();
    if lines.len() <= 2 {
        return String::new();
    }
    let pad = " ".repeat(indent + 2);
    lines[1..lines.len() - 1]
        .iter()
        .map(|l| {
            let trimmed = l.strip_prefix("  ").unwrap_or(l);
            if trimmed.is_empty() {
                String::new()
            } else {
                format!("{pad}{trimmed}\n")
            }
        })
        .collect()
}

fn escape_str(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn opcode_has_u16_operand(op: Opcode) -> bool {
    matches!(
        op,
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
            | Opcode::Call
    )
}

fn opcode_to_mnemonic(op: Opcode) -> &'static str {
    match op {
        Opcode::Const => "CONST",
        Opcode::Pop => "POP",
        Opcode::Dup => "DUP",
        Opcode::StoreLocal => "STORE_LOCAL",
        Opcode::LoadLocal => "LOAD_LOCAL",
        Opcode::StoreGlobal => "STORE_GLOBAL",
        Opcode::LoadGlobal => "LOAD_GLOBAL",
        Opcode::LoadField => "LOAD_FIELD",
        Opcode::StoreField => "STORE_FIELD",
        Opcode::Add => "ADD",
        Opcode::Sub => "SUB",
        Opcode::Mul => "MUL",
        Opcode::Div => "DIV",
        Opcode::Eq => "EQ",
        Opcode::Lt => "LT",
        Opcode::Not => "NOT",
        Opcode::BitAnd => "BIT_AND",
        Opcode::BitOr => "BIT_OR",
        Opcode::BitXor => "BIT_XOR",
        Opcode::BitNot => "BIT_NOT",
        Opcode::Shl => "SHL",
        Opcode::Shr => "SHR",
        Opcode::MakeFunction => "MAKE_FUNCTION",
        Opcode::MakeClosure => "MAKE_CLOSURE",
        Opcode::MakeStruct => "MAKE_STRUCT",
        Opcode::MakeEnum => "MAKE_ENUM",
        Opcode::MakeInstance => "MAKE_INSTANCE",
        Opcode::MakeVariant => "MAKE_VARIANT",
        Opcode::MakeModule => "MAKE_MODULE",
        Opcode::GetVariantField => "GET_VARIANT_FIELD",
        Opcode::TypeOf => "TYPE_OF",
        Opcode::LoadCapture => "LOAD_CAPTURE",
        Opcode::StoreCapture => "STORE_CAPTURE",
        Opcode::Jump => "JUMP",
        Opcode::JumpIfFalse => "JUMP_IF_FALSE",
        Opcode::MatchTag => "MATCH_TAG",
        Opcode::Call => "CALL",
        Opcode::Return => "RETURN",
        Opcode::Halt => "HALT",
    }
}