//! 生成源码的进程内确定性规范化。
//!
//! 规范化只处理代码区段：统一换行为 LF、去除代码行尾空白、在紧贴前导记号的 `{`
//! 前补一个空格、将超过 100 列的普通函数签名参数逐行展开，并保证非空输出以
//! 换行结尾。字符串、原始字符串、字符字面量与注释的字节内容原样保留，因此不会
//! 改写字面量或注释语义。

const MAX_LINE_WIDTH: usize = 100;

/// 规范化生成的 Rust 源码。
///
/// 同一输入总是产生字节级相同的输出；对已规范化的输出再次调用不会改变结果。
pub fn format_source(source: &str) -> String {
    if source.is_empty() {
        return String::new();
    }

    let bytes = source.as_bytes();
    let mut output = Output::with_capacity(bytes.len() + 16);
    let mut state = State::Code;
    let mut block_depth = 0usize;
    let mut raw_hashes = 0usize;
    let mut index = 0usize;

    while index < bytes.len() {
        let byte = bytes[index];
        match state {
            State::Code => {
                if byte == b'\n' {
                    output.code_newline();
                    index += 1;
                    continue;
                }
                if byte == b'\r' {
                    output.code_newline();
                    index += if bytes.get(index + 1) == Some(&b'\n') {
                        2
                    } else {
                        1
                    };
                    continue;
                }
                if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
                    output.protected(b'/');
                    output.protected(b'/');
                    index += 2;
                    state = State::LineComment;
                    continue;
                }
                if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
                    output.protected(b'/');
                    output.protected(b'*');
                    index += 2;
                    block_depth = 1;
                    state = State::BlockComment;
                    continue;
                }
                if let Some((prefix_end, hashes)) = raw_string_prefix(bytes, index) {
                    for &prefix in &bytes[index..prefix_end] {
                        output.protected(prefix);
                    }
                    index = prefix_end;
                    raw_hashes = hashes;
                    state = State::RawString;
                    continue;
                }
                if is_token_boundary(bytes, index)
                    && matches!(byte, b'b' | b'c')
                    && bytes.get(index + 1) == Some(&b'"')
                {
                    output.protected(byte);
                    output.protected(b'"');
                    index += 2;
                    state = State::String;
                    continue;
                }
                if byte == b'"' {
                    output.protected(b'"');
                    index += 1;
                    state = State::String;
                    continue;
                }
                if byte == b'b'
                    && is_token_boundary(bytes, index)
                    && bytes.get(index + 1) == Some(&b'\'')
                    && let Some(end) = char_literal_end(source, bytes, index + 1)
                {
                    for &literal in &bytes[index..end] {
                        output.protected(literal);
                    }
                    index = end;
                    continue;
                }
                if byte == b'\''
                    && let Some(end) = char_literal_end(source, bytes, index)
                {
                    for &literal in &bytes[index..end] {
                        output.protected(literal);
                    }
                    index = end;
                    continue;
                }
                if byte == b'{' {
                    let previous = output.bytes.last().copied();
                    if previous.is_some_and(needs_brace_space) {
                        output.code(b' ');
                    }
                    output.code(b'{');
                    index += 1;
                    continue;
                }
                output.code(byte);
                index += 1;
            }
            State::LineComment => {
                if byte == b'\n' || byte == b'\r' {
                    state = State::Code;
                    output.code_newline();
                    index += if byte == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                        2
                    } else {
                        1
                    };
                    continue;
                }
                output.protected(byte);
                index += 1;
            }
            State::BlockComment => {
                if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
                    output.protected(b'/');
                    output.protected(b'*');
                    block_depth += 1;
                    index += 2;
                    continue;
                }
                if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                    output.protected(b'*');
                    output.protected(b'/');
                    block_depth -= 1;
                    index += 2;
                    if block_depth == 0 {
                        state = State::Code;
                    }
                    continue;
                }
                output.protected(byte);
                index += 1;
            }
            State::String => {
                if byte == b'\\' {
                    output.protected(byte);
                    index += 1;
                    if let Some(&escaped) = bytes.get(index) {
                        output.protected(escaped);
                        index += 1;
                    }
                    continue;
                }
                if byte == b'"' {
                    output.protected(b'"');
                    index += 1;
                    state = State::Code;
                    continue;
                }
                output.protected(byte);
                index += 1;
            }
            State::RawString => {
                if byte == b'"'
                    && bytes
                        .get(index + 1..index + 1 + raw_hashes)
                        .is_some_and(|hashes| hashes.iter().all(|&hash| hash == b'#'))
                {
                    output.protected(b'"');
                    index += 1;
                    for _ in 0..raw_hashes {
                        output.protected(b'#');
                        index += 1;
                    }
                    state = State::Code;
                    continue;
                }
                output.protected(byte);
                index += 1;
            }
        }
    }

    let (normalized, line_protected) = output.finish();
    wrap_long_function_signatures(&normalized, &line_protected)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Code,
    LineComment,
    BlockComment,
    String,
    RawString,
}

struct Output {
    bytes: Vec<u8>,
    trailing_ws: Option<usize>,
    line_protected: Vec<bool>,
    current_line_protected: bool,
}

impl Output {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
            trailing_ws: None,
            line_protected: Vec::new(),
            current_line_protected: false,
        }
    }

    fn code(&mut self, byte: u8) {
        if matches!(byte, b' ' | b'\t') {
            self.trailing_ws.get_or_insert(self.bytes.len());
            self.bytes.push(byte);
        } else {
            self.trailing_ws = None;
            self.bytes.push(byte);
        }
    }

    fn protected(&mut self, byte: u8) {
        self.trailing_ws = None;
        self.bytes.push(byte);
        if byte == b'\n' {
            self.line_protected.push(true);
            self.current_line_protected = false;
        } else {
            self.current_line_protected = true;
        }
    }

    fn code_newline(&mut self) {
        if let Some(start) = self.trailing_ws.take() {
            self.bytes.truncate(start);
        }
        self.bytes.push(b'\n');
        self.line_protected.push(self.current_line_protected);
        self.current_line_protected = false;
    }

    fn finish(mut self) -> (String, Vec<bool>) {
        if let Some(start) = self.trailing_ws.take() {
            self.bytes.truncate(start);
        }
        if !self.bytes.is_empty() && self.bytes.last() != Some(&b'\n') {
            self.bytes.push(b'\n');
            self.line_protected.push(self.current_line_protected);
        }
        let source =
            String::from_utf8(self.bytes).expect("formatting only inserts or removes ASCII");
        (source, self.line_protected)
    }
}

/// 对不含字符串或注释的普通函数签名按固定缩进展开过长参数列表。
fn wrap_long_function_signatures(source: &str, line_protected: &[bool]) -> String {
    let mut output = String::with_capacity(source.len() + 64);
    for (index, line) in source.split_inclusive('\n').enumerate() {
        let protected = line_protected.get(index).copied().unwrap_or(true);
        let content = line.strip_suffix('\n').unwrap_or(line);
        if !protected
            && content.chars().count() > MAX_LINE_WIDTH
            && let Some(wrapped) = wrap_function_signature(content)
        {
            output.push_str(&wrapped);
        } else {
            output.push_str(line);
            if !line.ends_with('\n') {
                output.push('\n');
            }
        }
    }
    output
}

fn wrap_function_signature(line: &str) -> Option<String> {
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let indent = &line[..indent_len];
    let rest = &line[indent_len..];
    if !is_function_declaration(rest) {
        return None;
    }

    let bytes = rest.as_bytes();
    let mut cursor = rest.find("fn ")? + 3;
    while bytes.get(cursor).is_some_and(|byte| byte.is_ascii_whitespace()) {
        cursor += 1;
    }
    while bytes.get(cursor).is_some_and(|byte| !matches!(byte, b'(' | b'<' | b' ' | b'\t')) {
        cursor += 1;
    }
    if bytes.get(cursor) == Some(&b'<') {
        let mut depth = 0usize;
        while cursor < bytes.len() {
            match bytes[cursor] {
                b'<' => depth += 1,
                b'>' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        cursor += 1;
                        break;
                    }
                }
                _ => {}
            }
            cursor += 1;
        }
        while bytes.get(cursor).is_some_and(|byte| byte.is_ascii_whitespace()) {
            cursor += 1;
        }
    }
    if bytes.get(cursor) != Some(&b'(') {
        return None;
    }
    let open = cursor;

    let mut paren = 0i32;
    let mut angle = 0i32;
    let mut bracket = 0i32;
    let mut close = None;
    let mut separators = Vec::new();
    for (offset, &byte) in bytes.iter().enumerate().skip(open) {
        match byte {
            b'(' => paren += 1,
            b')' => {
                paren -= 1;
                if paren == 0 {
                    close = Some(offset);
                    break;
                }
            }
            b'<' => angle += 1,
            b'>' => angle = (angle - 1).max(0),
            b'[' => bracket += 1,
            b']' => bracket = (bracket - 1).max(0),
            b',' if paren == 1 && angle == 0 && bracket == 0 => separators.push(offset),
            _ => {}
        }
    }
    let close = close?;

    let mut params = Vec::new();
    let mut start = open + 1;
    for separator in separators {
        let param = rest[start..separator].trim();
        if !param.is_empty() {
            params.push(param);
        }
        start = separator + 1;
    }
    let last = rest[start..close].trim();
    if !last.is_empty() {
        params.push(last);
    }
    if params.is_empty() {
        return None;
    }

    let mut wrapped = String::with_capacity(line.len() + params.len() * 4);
    wrapped.push_str(&line[..indent_len + open + 1]);
    wrapped.push('\n');
    for param in params {
        wrapped.push_str(indent);
        wrapped.push_str("    ");
        wrapped.push_str(param);
        wrapped.push_str(",\n");
    }
    wrapped.push_str(indent);
    wrapped.push_str(&rest[close..]);
    wrapped.push('\n');
    Some(wrapped)
}

fn is_function_declaration(rest: &str) -> bool {
    rest.starts_with("fn ")
        || rest.starts_with("pub fn ")
        || rest.starts_with("pub const fn ")
        || rest.starts_with("pub unsafe fn ")
        || rest.starts_with("pub async fn ")
        || rest.starts_with("pub const unsafe fn ")
        || rest.starts_with("pub unsafe extern ")
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_token_boundary(bytes: &[u8], index: usize) -> bool {
    index == 0 || !is_ident_byte(bytes[index - 1])
}

fn needs_brace_space(previous: u8) -> bool {
    is_ident_byte(previous) || matches!(previous, b')' | b']' | b'>' | b'}')
}

/// 识别 `r"..."`、`r#"..."#`、`br#"..."#` 与 `cr#"..."#` 的开头。
fn raw_string_prefix(bytes: &[u8], index: usize) -> Option<(usize, usize)> {
    if !is_token_boundary(bytes, index) {
        return None;
    }
    let first = *bytes.get(index)?;
    let mut cursor = index;
    if matches!(first, b'b' | b'c') {
        cursor += 1;
    }
    if bytes.get(cursor) != Some(&b'r') {
        return None;
    }
    cursor += 1;
    let mut hashes = 0usize;
    while bytes.get(cursor) == Some(&b'#') {
        hashes += 1;
        cursor += 1;
    }
    (bytes.get(cursor) == Some(&b'"')).then_some((cursor + 1, hashes))
}

/// 返回字符字面量的结束位置（不含）；生命周期与标签返回 `None`。
fn char_literal_end(source: &str, bytes: &[u8], quote: usize) -> Option<usize> {
    let content = quote + 1;
    if bytes.get(content) == Some(&b'\\') {
        let mut cursor = content + 1;
        match bytes.get(cursor)? {
            b'x' => cursor += 3,
            b'u' if bytes.get(cursor + 1) == Some(&b'{') => {
                let mut close = cursor + 2;
                while close < bytes.len() && bytes[close] != b'}' {
                    close += 1;
                }
                if close >= bytes.len() {
                    return None;
                }
                cursor = close + 1;
            }
            _ => cursor += 1,
        }
        return (bytes.get(cursor) == Some(&b'\'')).then_some(cursor + 1);
    }

    let character = source.get(content..)?.chars().next()?;
    if character == '\'' || character == '\n' || character == '\r' {
        return None;
    }
    let end = content + character.len_utf8();
    (bytes.get(end) == Some(&b'\'')).then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::format_source;

    fn formatted(source: &str) -> String {
        format_source(source)
    }

    #[test]
    fn normalizes_code_whitespace_and_empty_blocks() {
        let source = "fn generated_0(){}  \r\nfn generated_1(){}\t\r\n";
        let expected = "fn generated_0() {}\nfn generated_1() {}\n";
        assert_eq!(formatted(source), expected);
        assert_eq!(formatted(expected), expected);
    }

    #[test]
    fn normalizes_brace_spacing_after_aggregate_tokens() {
        assert_eq!(formatted("impl<T> Foo<T>{}"), "impl<T> Foo<T> {}\n");
        assert_eq!(formatted("struct Empty{}"), "struct Empty {}\n");
        assert_eq!(formatted("let value = vec!{1, 2};"), "let value = vec!{1, 2};\n");
        assert_eq!(formatted("fn f(){ if true{} }"), "fn f() { if true {} }\n");
    }

    #[test]
    fn preserves_string_literal_contents() {
        let source = "fn f() { let a=\"fn x(){}  \\r\\n\"; let b=\"brace { and }  \"; }\n";
        assert_eq!(formatted(source), source);
        let multiline = "fn f() {\n    let value = \"line { }  \r\nnext\";\n}\n";
        assert_eq!(formatted(multiline), multiline.trim_end_matches('\n').to_owned() + "\n");
        let raw = "fn f() {\n    let value = r#\"fn raw(){}  \r\n\"#;\n}\n";
        assert_eq!(formatted(raw), raw);
    }

    #[test]
    fn preserves_byte_and_c_strings_and_raw_hashes() {
        let source = concat!(
            "fn f() {\n",
            "    let byte = b\"bytes {} \\\" quote\";\n",
            "    let cstr = c\"text {} \";\n",
            "    let raw = br##\"raw {} \"# still raw\"##;\n",
            "    let craw = cr#\"c raw {}\"#;\n",
            "}\n",
        );
        assert_eq!(formatted(source), source);
    }

    #[test]
    fn preserves_char_literals_and_lifetimes() {
        let source = concat!(
            "fn f<'a>(value: &'a str) -> char {\n",
            "    let open = '{';\n",
            "    let close = '}';\n",
            "    let quote = '\\'';\n",
            "    let hex = '\\x7b';\n",
            "    let unicode = '\\u{7d}';\n",
            "    let byte = b'{';\n",
            "    let emoji = '🚀';\n",
            "    let label = 'block: loop {\n",
            "        break 'block;\n",
            "    };\n",
            "    if true { open }\n",
            "}\n",
        );
        assert_eq!(formatted(source), source);
    }

    #[test]
    fn preserves_line_and_nested_block_comments() {
        let source = concat!(
            "fn f(){} // comment {} (){}  \r\n",
            "fn g() { /* outer {} /* inner */ tail */ let x = 1; }\n",
        );
        let expected = concat!(
            "fn f() {} // comment {} (){}  \n",
            "fn g() { /* outer {} /* inner */ tail */ let x = 1; }\n",
        );
        assert_eq!(formatted(source), expected);
        assert_eq!(formatted(expected), expected);
    }

    #[test]
    fn preserves_generics_and_macro_format_strings() {
        let source = concat!(
            "impl<T: Fn() -> ()> Wrapper<T>{\n",
            "    fn format(&self, value: i32) -> String {\n",
            "        format!(\"{} {:?}\", value, value)\n",
            "    }\n",
            "}\n",
        );
        let expected = concat!(
            "impl<T: Fn() -> ()> Wrapper<T> {\n",
            "    fn format(&self, value: i32) -> String {\n",
            "        format!(\"{} {:?}\", value, value)\n",
            "    }\n",
            "}\n",
        );
        assert_eq!(formatted(source), expected);
        assert_eq!(formatted(expected), expected);
    }

    #[test]
    fn wraps_long_function_signatures_without_touching_protected_lines() {
        let line = "    pub fn broadcast_on_listened(&self, input: rureal_core::RsMap<i32, String>, borrowed: &rureal_core::RsMap<i32, String>) -> bool {";
        let expected = concat!(
            "    pub fn broadcast_on_listened(\n",
            "        &self,\n",
            "        input: rureal_core::RsMap<i32, String>,\n",
            "        borrowed: &rureal_core::RsMap<i32, String>,\n",
            "    ) -> bool {\n",
        );
        let source = format!("{line}\n");
        assert_eq!(formatted(&source), expected);
        assert_eq!(formatted(&formatted(&source)), expected);

        let comment = format!("// {line}\n");
        assert_eq!(formatted(&comment), comment);
        let string = format!("fn f() {{ let s = \"{line}\"; }}\n");
        assert_eq!(formatted(&string), string);
    }

    #[test]
    fn formatting_is_idempotent_and_stable() {
        let source = "mod m {\r\n  fn a(){}\t\r\n  // comment {}  \r\n  fn b(){ let s = r#\"{}  \"#; /* {} */ }\r\n}\r\n";
        let first = formatted(source);
        let second = formatted(source);
        let third = formatted(&first);
        assert_eq!(first, second);
        assert_eq!(first, third);
        assert!(first.ends_with('\n'));
        assert!(!first.ends_with("\n\n"));
        assert!(!first.contains('\r'));
    }

    #[test]
    fn prefixes_are_not_confused_with_identifiers() {
        let source = concat!(
            "fn bravo(bar: bool) {\n",
            "    let borrow = bar\n",
            "    let raw_ident = r#type;\n",
            "    let text = \"{}\";\n",
            "}\n",
        );
        assert_eq!(formatted(source), source);
    }

    #[test]
    fn empty_input_stays_empty() {
        assert_eq!(formatted(""), "");
        assert_eq!(formatted("   "), "");
    }
}
