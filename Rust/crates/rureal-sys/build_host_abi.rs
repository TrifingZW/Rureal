//! Generate the Rust projection of the host table and module export schemas.

use std::{fmt::Write as _, fs, path::Path};

const SCHEMA: &str = "host_abi.inl";

fn rust_type(wire: &str) -> &str {
    match wire {
        "int32" => "i32",
        "uint8" => "u8",
        "uint32" => "u32",
        "uint64" => "u64",
        "HostAbi::HostTableIn" => "*const crate::RsHostTable",
        "HostAbi::EntryUtf8" | "HostAbi::CallUtf8" => "*const c_char",
        "HostAbi::BoundAddress" => "*const c_void",
        _ => panic!("unknown host ABI wire type: {wire}"),
    }
}

fn fields<const N: usize>(source: &str) -> [&str; N] {
    source
        .split(',')
        .map(str::trim)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap_or_else(|_| panic!("expected {N} host ABI fields: {source}"))
}

fn parameters(source: &str) -> impl Iterator<Item = (String, &str)> {
    source.split(',').map(str::trim).filter(|param| !param.is_empty()).map(|param| {
        let (ty, name) = param.split_once(' ').expect("typed ABI parameter");
        (super::upper_snake(name.trim()).to_ascii_lowercase(), ty)
    })
}

fn rust_return(ty: &str) -> String {
    if ty == "void" {
        String::new()
    } else {
        format!(" -> {}", rust_type(ty))
    }
}

pub fn generate(out: &Path) {
    println!("cargo:rerun-if-changed={SCHEMA}");
    let source = fs::read_to_string(SCHEMA).expect("read host ABI schema");
    let mut rows =
        source.lines().map(str::trim).filter(|row| !row.is_empty() && !row.starts_with("//"));
    let version = rows.next().expect("host ABI version row");
    let [version, prefix, slots] = fields(
        version
            .strip_prefix("RUREAL_HOST_VERSION(")
            .and_then(|row| row.strip_suffix(')'))
            .expect("host ABI version row"),
    )
    .map(|number| number.parse::<usize>().expect("host ABI version/layout number"));

    let mut aliases = String::new();
    let mut header = String::new();
    let mut payload = String::new();
    let mut checks = String::new();
    let mut required = String::new();
    let mut next_slot = 0;
    for row in rows {
        let (kind, args) = row
            .strip_prefix("RUREAL_HOST_")
            .and_then(|row| row.split_once('('))
            .expect("host ABI row");
        let args = args.strip_suffix(')').expect("host ABI row terminator");
        let (field, slot) = match kind {
            "HEADER" => {
                assert_eq!(next_slot, 0, "host ABI header must precede the payload");
                let [_, field, ty, _, offset] = fields(args);
                let ty = rust_type(ty);
                let offset = offset.parse::<usize>().expect("host ABI header offset");
                writeln!(header, "    pub {field}: {ty},").unwrap();
                writeln!(checks, "    assert!(offset_of!(RsHostHeader, {field}) == {offset});")
                    .unwrap();
                writeln!(checks, "    assert!(offset_of!(RsHostTable, {field}) == {offset});")
                    .unwrap();
                continue;
            }
            "TEXT" => {
                let [_, field, ty, slot] = fields(args);
                assert_eq!(ty, "EntryUtf8", "unknown host metadata contract");
                let ty = rust_type("HostAbi::EntryUtf8");
                writeln!(payload, "    /// Nullable, immutable NUL-terminated UTF-8 borrowed through entry.\n    pub {field}: {ty},").unwrap();
                (field, slot)
            }
            "CALLBACK" => {
                let (head, rest) = args.split_once('(').expect("host callback parameter list");
                let (params, tail) = rest.split_once("),").expect("host callback policy");
                let [native, field, _, alias, cc, ret] =
                    fields(head.trim_end().strip_suffix(',').expect("host callback signature"));
                let [presence, slot] = fields(tail);
                assert_eq!(cc, "C", "unsupported host calling convention");
                let mut signature = String::new();
                for (name, ty) in parameters(params) {
                    write!(signature, "{name}: {}, ", rust_type(ty)).unwrap();
                }
                let signature = signature.trim_end_matches(", ");
                writeln!(aliases, "/// Non-null UTF-8 inputs are borrowed only for this call.")
                    .unwrap();
                if ret == "HostAbi::BoundAddress" {
                    writeln!(
                        aliases,
                        "/// Returns a borrowed callable address, or null on lookup failure."
                    )
                    .unwrap();
                }
                let ret = rust_return(ret);
                writeln!(aliases, "pub type {alias} = unsafe extern \"C\" fn({signature}){ret};")
                    .unwrap();
                writeln!(payload, "    /// {presence} at entry. Non-null addresses must stay callable for the module's use.\n    pub {field}: Option<{alias}>,").unwrap();
                writeln!(checks, "    assert!(size_of::<Option<{alias}>>() == pointer_size);\n    assert!(align_of::<Option<{alias}>>() == pointer_size);").unwrap();
                match presence {
                    "Required" => writeln!(
                        required,
                        "        if self.{field}.is_none() {{ return Some({native:?}); }}"
                    )
                    .unwrap(),
                    "Optional" => (),
                    _ => panic!("unknown host callback presence: {presence}"),
                }
                (field, slot)
            }
            _ => panic!("unknown host ABI row: {row}"),
        };
        let slot = slot.parse::<usize>().expect("host ABI pointer slot");
        assert_eq!(slot, next_slot, "host ABI pointer slots must be consecutive and ordered");
        next_slot += 1;
        let offset = match slot {
            0 => prefix.to_string(),
            1 => format!("{prefix} + pointer_size"),
            _ => format!("{prefix} + {slot} * pointer_size"),
        };
        writeln!(checks, "    assert!(offset_of!(RsHostTable, {field}) == {offset});").unwrap();
    }
    assert_eq!(slots, next_slot, "host ABI payload slot count");

    let generated = format!(
        "// Generated from {SCHEMA}.
/// Host ABI version; startup requires an exact match.
pub const ABI_VERSION: i32 = {version};
/// Size a complete table must advertise at entry.
pub const HOST_TABLE_SIZE: i32 = ({prefix} + {slots} * size_of::<usize>()) as i32;

{aliases}
/// Fixed prefix readable even when the advertised version or size is incompatible.
#[repr(C)]
pub struct RsHostHeader {{
{header}}}

/// Entry-borrowed table; the receiver copies it without retaining the table pointer.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct RsHostTable {{
{header}{payload}}}

impl RsHostTable {{
    /// The first required callback missing from this table, if any.
    pub fn missing_required_callback(&self) -> Option<&'static str> {{
{required}        None
    }}
}}

const _: () = {{
    use core::mem::{{align_of, offset_of, size_of}};
    let pointer_size = size_of::<usize>();
    assert!(size_of::<RsHostHeader>() == {prefix});
    assert!(align_of::<RsHostHeader>() == align_of::<i32>());
    assert!(size_of::<RsHostTable>() == HOST_TABLE_SIZE as usize);
    assert!(align_of::<RsHostTable>() == pointer_size);
{checks}}};
",
    );
    fs::write(out.join("host_abi.rs"), generated).expect("write host ABI declarations");
}

pub fn generate_exports(out: &Path) {
    const EXPORTS: &str = "module_exports.inl";
    println!("cargo:rerun-if-changed={EXPORTS}");
    let source = fs::read_to_string(EXPORTS).expect("read module export schema");
    let mut aliases = String::new();
    let mut matcher = String::new();
    let mut definitions = String::new();
    for row in source.lines().map(str::trim).filter(|row| !row.is_empty() && !row.starts_with("//"))
    {
        let args = row
            .strip_prefix("RUREAL_MODULE_EXPORT(")
            .and_then(|row| row.strip_suffix(')'))
            .expect("module export row");
        let (head, rest) = args.split_once('(').expect("module export parameter list");
        let (params, tail) = rest.split_once("),").expect("module export loader policy");
        let [name, _, alias, symbol, cc, safety, ret] =
            fields(head.trim_end().strip_suffix(',').expect("module export signature"));
        let [phase, presence] = fields(tail);
        assert_eq!(cc, "C", "unsupported module calling convention");
        assert!(matches!(phase, "Probe" | "BeforeEntry" | "AfterEntry"));
        assert!(matches!(presence, "Required" | "Optional"));
        let (safety, docs) = match safety {
            "Safe" => ("", ""),
            "Unsafe" => (
                "unsafe ",
                "        /// # Safety\n        /// The caller must satisfy the pointer and callback contract of entry.\n",
            ),
            _ => panic!("unknown module export safety: {safety}"),
        };
        let ret = rust_return(ret);
        let mut signature = Vec::new();
        let mut arguments = Vec::new();
        for (param, wire) in parameters(params) {
            signature.push(format!("{param}: {}", rust_type(wire)));
            arguments.push(param);
        }
        let signature = signature.join(", ");
        let macro_signature = signature.replace("crate::", "$crate::");
        let macro_ret = ret.replace("crate::", "$crate::");
        let arguments = arguments.join(", ");
        let binding = super::upper_snake(name).to_ascii_lowercase();
        writeln!(aliases, "/// C ABI signature of `{symbol}`.\npub type {alias} = {safety}extern \"{cc}\" fn({signature}){ret};").unwrap();
        if name == "Fingerprint" {
            // `#[entry]` emits the single cdylib fingerprint export; the module
            // export macro must not define a second one.
            continue;
        }
        writeln!(matcher, "        {name} = ${binding}:expr;").unwrap();
        writeln!(definitions, "{docs}        #[unsafe(no_mangle)]\n        pub {safety}extern \"{cc}\" fn {symbol}({macro_signature}){macro_ret} {{\n            (${binding})({arguments})\n        }}\n        const _: $crate::{alias} = {symbol};").unwrap();
    }
    let generated = format!(
        "// Generated from {EXPORTS}.
{aliases}
#[doc(hidden)]
#[macro_export]
macro_rules! __rureal_module_exports {{
    (
{matcher}    ) => {{
{definitions}    }};
}}
"
    );
    fs::write(out.join("module_exports.rs"), generated).expect("write module export declarations");
}
