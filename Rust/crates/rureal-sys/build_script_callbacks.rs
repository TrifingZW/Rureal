//! Generate Rust projections of the shared script callback typedefs.

use std::{collections::BTreeSet, fmt::Write as _, fs, path::Path};

const SCHEMA: &str = "script_callbacks.inl";

/// Split a macro row on commas that are not inside parentheses or a string literal.
fn split_fields(source: &str) -> Vec<&str> {
    let mut fields = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let mut in_string = false;
    for (index, byte) in source.bytes().enumerate() {
        match byte {
            b'"' => in_string = !in_string,
            b'(' if !in_string => depth += 1,
            b')' if !in_string => depth -= 1,
            b',' if !in_string && depth == 0 => {
                fields.push(source[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    fields.push(source[start..].trim());
    fields
}

fn rust_type(wire: &str) -> &'static str {
    match wire {
        "int32" => "i32",
        "uint64" => "u64",
        "uint32" => "u32",
        "HostAbi::ScriptCallContext" => "*const RsScriptCallContext",
        _ => panic!("unknown script callback wire type: {wire}"),
    }
}

fn rust_return(wire: &str) -> String {
    if wire == "void" {
        String::new()
    } else {
        format!(" -> {}", rust_type(wire))
    }
}

fn unquote(text: &str) -> &str {
    text.trim().trim_matches('"')
}

/// Rust alias names declared by the shared callback schema.
pub fn declared_aliases() -> BTreeSet<String> {
    fs::read_to_string(SCHEMA)
        .expect("read script callback schema")
        .lines()
        .map(str::trim)
        .filter_map(|row| row.strip_prefix("RUREAL_SCRIPT_CALLBACK("))
        .filter_map(|row| {
            split_fields(row.strip_suffix(')').expect("callback row terminator")).first().copied()
        })
        .map(str::to_owned)
        .collect()
}

pub fn generate(out: &Path) {
    println!("cargo:rerun-if-changed={SCHEMA}");
    let source = fs::read_to_string(SCHEMA).expect("read script callback schema");
    let mut aliases = String::new();
    let mut contracts = String::new();
    let mut seen = BTreeSet::new();
    for row in source.lines().map(str::trim).filter(|row| !row.is_empty() && !row.starts_with("//"))
    {
        let args = row
            .strip_prefix("RUREAL_SCRIPT_CALLBACK(")
            .and_then(|row| row.strip_suffix(')'))
            .expect("script callback row");
        let fields = split_fields(args);
        let [rust, native, convention, return_type, parameters, doc] = fields.as_slice() else {
            panic!("invalid script callback row: {row}");
        };
        assert_eq!(*convention, "C", "unsupported script callback convention: {row}");
        assert_eq!(*native, format!("F{rust}"), "native alias must be F<RustAlias>: {row}");
        assert!(seen.insert((*rust).to_owned()), "duplicate script callback alias: {row}");
        let parameters = parameters
            .strip_prefix('(')
            .and_then(|params| params.strip_suffix(')'))
            .expect("script callback parameter list");
        let mut signature = String::new();
        for parameter in parameters.split(',').map(str::trim).filter(|param| !param.is_empty()) {
            let (ty, name) = parameter.split_once(' ').expect("typed script callback parameter");
            let name = super::upper_snake(name.trim()).to_ascii_lowercase();
            write!(signature, "{name}: {}, ", rust_type(ty)).unwrap();
        }
        let signature = signature.trim_end_matches(", ");
        let return_type = rust_return(return_type);
        writeln!(
            aliases,
            "/// {}\n/// Borrowed for the module lifetime; owned by the module; the host must not free it.\n\
             pub type {rust} = unsafe extern \"C\" fn({signature}){return_type};",
            unquote(doc)
        )
        .unwrap();
        writeln!(
            contracts,
            "    ScriptCallbackContract {{ name: {rust:?}, key: {key:?}, native: {native:?} }},",
            key = format!("fn_{rust}")
        )
        .unwrap();
    }
    assert_eq!(seen.len(), 4, "every script callback must be declared once");
    let generated = format!(
        "// Generated from {SCHEMA}.
/// Wire token and aliases for one shared script callback typedef.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptCallbackContract {{
    /// Rust type alias.
    pub name: &'static str,
    /// Descriptor field wire token used by `script_descriptors.inl`.
    pub key: &'static str,
    /// Native C++ type alias.
    pub native: &'static str,
}}

/// Callback addresses are module-owned and borrowed for the module lifetime.
pub const SCRIPT_CALLBACK_CONTRACTS: &[ScriptCallbackContract] = &[
{contracts}];
{aliases}"
    );
    fs::write(out.join("script_callbacks.rs"), generated).expect("write script callback types");
}
