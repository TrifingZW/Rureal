//! Generate the Rust projection of the shared script descriptor schema.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::Path,
};

const SCHEMA: &str = "script_descriptors.inl";
const CONTRACTS: &str = "script_pointer_contracts.inl";

/// Split a macro row on commas that are not inside a string literal.
fn split_fields(source: &str) -> Vec<&str> {
    let mut fields = Vec::new();
    let mut start = 0;
    let mut in_string = false;
    for (index, byte) in source.bytes().enumerate() {
        match byte {
            b'"' => in_string = !in_string,
            b',' if !in_string => {
                fields.push(source[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    fields.push(source[start..].trim());
    fields
}

fn rust_type(wire: &str) -> String {
    match wire {
        "int32" => "i32".to_owned(),
        "uint32" => "u32".to_owned(),
        "uint64" => "u64".to_owned(),
        "int64" => "i64".to_owned(),
        "double" => "f64".to_owned(),
        "utf8" => "*const c_char".to_owned(),
        "utf8_array" => "*const *const c_char".to_owned(),
        "uint8_ptr" => "*mut u8".to_owned(),
        "int32_ptr" => "*const i32".to_owned(),
        "void_ptr" => "*const c_void".to_owned(),
        _ if wire.starts_with("desc_") => format!("*const {}", &wire["desc_".len()..]),
        _ if wire.starts_with("fn_") => format!("Option<{}>", &wire["fn_".len()..]),
        _ if wire.starts_with("inline_") => wire["inline_".len()..].to_owned(),
        _ => panic!("unknown script descriptor wire type: {wire}"),
    }
}

fn is_pointer_wire(wire: &str) -> bool {
    matches!(wire, "utf8" | "utf8_array" | "uint8_ptr" | "int32_ptr" | "void_ptr")
        || wire.starts_with("desc_")
        || wire.starts_with("fn_")
}

/// One machine-readable contract row for a borrowed pointer field.
struct PointerContract {
    rust: String,
    field: String,
    native_field: String,
    nullability: String,
    borrow: String,
    ownership: String,
    release: String,
    pairing: String,
    pairing_native: String,
}

fn parse_contracts() -> BTreeMap<(String, String), PointerContract> {
    println!("cargo:rerun-if-changed={CONTRACTS}");
    let source = fs::read_to_string(CONTRACTS).expect("read script pointer contract schema");
    let mut contracts = BTreeMap::new();
    for row in source.lines().map(str::trim).filter(|row| !row.is_empty() && !row.starts_with("//"))
    {
        if row.starts_with("RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(")
            || row == "RUREAL_SCRIPT_POINTER_CONTRACTS_END()"
        {
            continue;
        }
        let args = row
            .strip_prefix("RUREAL_SCRIPT_POINTER_CONTRACT(")
            .and_then(|row| row.strip_suffix(')'))
            .expect("script pointer contract row");
        let fields = split_fields(args);
        let [
            rust,
            native,
            field,
            native_field,
            nullability,
            borrow,
            ownership,
            release,
            pairing,
            pairing_native,
        ] = fields.as_slice()
        else {
            panic!("invalid script pointer contract row: {row}");
        };
        assert_eq!(
            *native,
            format!("F{rust}"),
            "native pointer owned type must be F<RustStruct>: {row}"
        );
        assert!(!native_field.is_empty(), "pointer contract is missing a native field: {row}");
        assert!(*pairing_native == "None" || !pairing_native.is_empty());
        assert!(
            matches!(*nullability, "Nullable" | "NonNull" | "CountPaired" | "Paired"),
            "unknown pointer nullability: {row}"
        );
        assert!(
            matches!(*borrow, "Registration" | "Call" | "HostCall" | "ModuleLifetime"),
            "unknown pointer borrow: {row}"
        );
        assert!(matches!(*ownership, "Module" | "Host"), "unknown pointer ownership: {row}");
        assert_eq!(*release, "HostMustNotFree", "unknown pointer release: {row}");
        assert!(
            *pairing == "None" || matches!(*nullability, "CountPaired" | "Paired"),
            "pairing requires paired nullability: {row}"
        );
        assert_eq!(
            *pairing == "None",
            *pairing_native == "None",
            "pairing Rust and native fields must both be present or both be None: {row}"
        );
        let key = ((*rust).to_owned(), (*field).to_owned());
        let contract = PointerContract {
            rust: (*rust).to_owned(),
            field: (*field).to_owned(),
            native_field: (*native_field).to_owned(),
            nullability: (*nullability).to_owned(),
            borrow: (*borrow).to_owned(),
            ownership: (*ownership).to_owned(),
            release: (*release).to_owned(),
            pairing: (*pairing).to_owned(),
            pairing_native: (*pairing_native).to_owned(),
        };
        assert!(contracts.insert(key, contract).is_none(), "duplicate pointer contract: {row}");
    }
    assert!(!contracts.is_empty(), "pointer contract schema is empty");
    contracts
}

fn validate_contracts(
    contracts: &BTreeMap<(String, String), PointerContract>,
    field_shapes: &BTreeMap<String, BTreeMap<String, bool>>,
    native_field_shapes: &BTreeMap<String, BTreeMap<String, bool>>,
) {
    for ((rust, field), contract) in contracts {
        let fields = field_shapes
            .get(rust)
            .unwrap_or_else(|| panic!("contract names an unknown struct: {rust}.{field}"));
        let pointer = fields
            .get(field)
            .unwrap_or_else(|| panic!("contract names an unknown field: {rust}.{field}"));
        assert!(*pointer, "contract names a non-pointer field: {rust}.{field}");
        let native_fields = native_field_shapes
            .get(rust)
            .unwrap_or_else(|| panic!("contract names an unknown native struct: F{rust}"));
        let native_pointer = native_fields.get(&contract.native_field).unwrap_or_else(|| {
            panic!("contract names an unknown native field: F{rust}.{}", contract.native_field)
        });
        assert!(
            *native_pointer,
            "contract names a non-pointer native field: F{rust}.{}",
            contract.native_field
        );
        if contract.pairing != "None" {
            let paired = fields
                .get(&contract.pairing)
                .unwrap_or_else(|| panic!("unknown pairing field: {rust}.{}", contract.pairing));
            let native_paired = native_fields.get(&contract.pairing_native).unwrap_or_else(|| {
                panic!("unknown native pairing field: F{rust}.{}", contract.pairing_native)
            });
            match contract.nullability.as_str() {
                "CountPaired" => {
                    assert!(!*paired, "count pairing must be scalar: {rust}.{}", contract.pairing);
                    assert!(
                        !*native_paired,
                        "native count pairing must be scalar: F{rust}.{}",
                        contract.pairing_native
                    );
                }
                "Paired" => {
                    assert!(
                        *paired,
                        "presence pairing must be a pointer: {rust}.{}",
                        contract.pairing
                    );
                    assert!(
                        *native_paired,
                        "native presence pairing must be a pointer: F{rust}.{}",
                        contract.pairing_native
                    );
                }
                _ => panic!("pairing is only valid for CountPaired or Paired: {rust}.{field}"),
            }
        } else {
            assert!(
                !matches!(contract.nullability.as_str(), "CountPaired" | "Paired"),
                "paired nullability requires a pairing field: {rust}.{field}"
            );
        }
    }
    for (rust, fields) in field_shapes {
        for (field, pointer) in fields {
            if *pointer {
                assert!(
                    contracts.contains_key(&(rust.clone(), field.clone())),
                    "pointer field has no contract: {rust}.{field}"
                );
            }
        }
    }
}

fn contract_doc(contract: &PointerContract, wire: &str) -> String {
    let mut document = format!(
        "Contract: nullability = {}; borrow = {}; ownership = {}; release = {}",
        contract.nullability, contract.borrow, contract.ownership, contract.release
    );
    if contract.pairing != "None" {
        write!(document, "; paired with {}", contract.pairing).unwrap();
    }
    write!(document, ".").unwrap();
    if wire.starts_with("fn_") {
        write!(document, " Callback key `{wire}`.").unwrap();
    }
    document
}

fn pointer_contract_table(contracts: &BTreeMap<(String, String), PointerContract>) -> String {
    let mut table = String::from(
        "/// Borrowed pointer contract declared by `script_pointer_contracts.inl`.\n\
         #[derive(Clone, Copy, Debug, PartialEq, Eq)]\n\
         pub struct PointerContract {\n\
         \x20   /// Rust struct that owns the field.\n\
         \x20   pub owner: &'static str,\n\
         \x20   /// Rust field name.\n\
         \x20   pub field: &'static str,\n\
         \x20   /// Native field name.\n\
         \x20   pub native_field: &'static str,\n\
         \x20   /// Nullable | NonNull | CountPaired | Paired.\n\
         \x20   pub nullability: &'static str,\n\
         \x20   /// Registration | Call | HostCall | ModuleLifetime.\n\
         \x20   pub borrow: &'static str,\n\
         \x20   /// Module | Host.\n\
         \x20   pub ownership: &'static str,\n\
         \x20   /// The receiving side never frees the pointee.\n\
         \x20   pub release: &'static str,\n\
         \x20   /// None, or the Rust field carrying the paired count/presence.\n\
         \x20   pub pairing: &'static str,\n\
         \x20   /// None, or the native field carrying the paired count/presence.\n\
         \x20   pub pairing_native: &'static str,\n\
         }\n\n\
         /// One entry per pointer-reached field in the shared descriptor schema.\n\
         pub const SCRIPT_POINTER_CONTRACTS: &[PointerContract] = &[\n",
    );
    for contract in contracts.values() {
        writeln!(
            table,
            "    PointerContract {{ owner: {:?}, field: {:?}, native_field: {:?}, nullability: {:?}, borrow: {:?}, ownership: {:?}, release: {:?}, pairing: {:?}, pairing_native: {:?} }},",
            contract.rust,
            contract.field,
            contract.native_field,
            contract.nullability,
            contract.borrow,
            contract.ownership,
            contract.release,
            contract.pairing,
            contract.pairing_native,
        )
        .unwrap();
    }
    table.push_str("];\n");
    table
}

fn inline_layout(inline: &BTreeMap<String, (usize, usize)>, wire: &str) -> (usize, usize) {
    let name = &wire["inline_".len()..];
    *inline
        .get(name)
        .unwrap_or_else(|| panic!("inline wire type {name} has no earlier payload row"))
}

fn wire_size(wire: &str, inline: &BTreeMap<String, (usize, usize)>) -> usize {
    match wire {
        "int32" | "uint32" => 4,
        "int64" | "uint64" | "double" | "utf8" | "utf8_array" | "uint8_ptr" | "int32_ptr"
        | "void_ptr" => 8,
        _ if wire.starts_with("desc_") || wire.starts_with("fn_") => 8,
        _ if wire.starts_with("inline_") => inline_layout(inline, wire).0,
        _ => panic!("unknown script descriptor wire type: {wire}"),
    }
}

fn wire_align(wire: &str, inline: &BTreeMap<String, (usize, usize)>) -> usize {
    match wire {
        "int32" | "uint32" => 4,
        _ if wire.starts_with("inline_") => inline_layout(inline, wire).1,
        _ => 8,
    }
}

fn unquote(text: &str) -> &str {
    text.trim().trim_matches('"')
}

/// One open schema section. Descriptors carry the fixed AbiVersion/Size prefix;
/// payloads are reached through a descriptor and have no prefix of their own.
enum Section {
    Descriptor {
        rust: String,
        native: String,
        size: usize,
        align: usize,
    },
    Payload {
        rust: String,
        native: String,
        size: usize,
        align: usize,
    },
}

impl Section {
    fn rust(&self) -> &str {
        match self {
            Self::Descriptor {
                rust,
                ..
            }
            | Self::Payload {
                rust,
                ..
            } => rust,
        }
    }

    fn native(&self) -> &str {
        match self {
            Self::Descriptor {
                native,
                ..
            }
            | Self::Payload {
                native,
                ..
            } => native,
        }
    }

    fn size(&self) -> usize {
        match self {
            Self::Descriptor {
                size,
                ..
            }
            | Self::Payload {
                size,
                ..
            } => *size,
        }
    }

    fn align(&self) -> usize {
        match self {
            Self::Descriptor {
                align,
                ..
            }
            | Self::Payload {
                align,
                ..
            } => *align,
        }
    }

    fn is_descriptor(&self) -> bool {
        matches!(self, Self::Descriptor { .. })
    }
}

struct Output {
    structs: String,
    layout: String,
    extra: String,
    fields: Vec<(String, Option<String>)>,
}

impl Output {
    fn new() -> Self {
        Self {
            structs: String::new(),
            layout: String::new(),
            extra: String::new(),
            fields: Vec::new(),
        }
    }

    fn push_struct(
        &mut self,
        doc: &str,
        rust: &str,
        size: usize,
        align: usize,
        defaultable: bool,
        derive_default: bool,
    ) {
        let derives = match (defaultable, derive_default) {
            (true, true) => "Clone, Copy, Default",
            (true, false) => "Clone, Copy",
            (false, _) => "Clone, Copy",
        };
        writeln!(
            self.structs,
            "/// {}\n#[repr(C)]\n#[derive({derives})]\npub struct {rust} {{",
            unquote(doc)
        )
        .unwrap();
        writeln!(self.layout, "    assert!(size_of::<{rust}>() == {size});").unwrap();
        writeln!(self.layout, "    assert!(align_of::<{rust}>() == {align});").unwrap();
        self.fields.clear();
    }

    // The descriptor row supplies the complete field contract in one call; a
    // parameter object would duplicate the reader's state without clarifying it.
    #[allow(clippy::too_many_arguments)]
    fn push_field(
        &mut self,
        rust: &str,
        rust_field: &str,
        wire: &str,
        offset: usize,
        default: Option<&str>,
        doc: &str,
        contract: Option<&str>,
    ) {
        writeln!(self.structs, "    /// {}", unquote(doc)).unwrap();
        if let Some(contract) = contract {
            writeln!(self.structs, "    ///").unwrap();
            writeln!(self.structs, "    /// {contract}").unwrap();
        }
        writeln!(self.structs, "    pub {rust_field}: {},", rust_type(wire)).unwrap();
        writeln!(self.layout, "    assert!(offset_of!({rust}, {rust_field}) == {offset});")
            .unwrap();
        self.fields.push((rust_field.to_owned(), default.map(str::to_owned)));
    }

    fn finish_struct(&mut self, rust: &str, emit_default: bool) {
        writeln!(self.structs, "}}\n").unwrap();
        writeln!(self.structs, "// SAFETY: Shared C-ABI descriptor rows only contain plain scalars,\n// integers, and borrowed pointers validated by the host before use.").unwrap();
        writeln!(self.structs, "unsafe impl Send for {rust} {{}}").unwrap();
        writeln!(self.structs, "unsafe impl Sync for {rust} {{}}\n").unwrap();
        if emit_default {
            writeln!(self.structs, "impl Default for {rust} {{").unwrap();
            writeln!(self.structs, "    fn default() -> Self {{").unwrap();
            writeln!(self.structs, "        Self {{").unwrap();
            for (field, default) in &self.fields {
                let value = default.as_deref().unwrap_or("Default::default()");
                writeln!(self.structs, "            {field}: {value},").unwrap();
            }
            writeln!(self.structs, "        }}").unwrap();
            writeln!(self.structs, "    }}").unwrap();
            writeln!(self.structs, "}}\n").unwrap();
        }
        self.fields.clear();
    }

    fn into_file(self, schema: &str) -> String {
        format!(
            "// Generated from {schema}.\n\
             {}\n\
             {}\n\
             #[cfg(target_pointer_width = \"64\")]\n\
             const _: () = {{\n\
             \x20   use core::mem::{{align_of, offset_of, size_of}};\n\
             {}}};\n",
            self.structs, self.extra, self.layout
        )
    }
}

pub fn generate(out: &Path) {
    println!("cargo:rerun-if-changed={SCHEMA}");
    let source = fs::read_to_string(SCHEMA).expect("read script descriptor schema");
    let mut descriptors = Output::new();
    let mut payloads = Output::new();
    let mut current: Option<Section> = None;
    let mut field_count = 0usize;
    let mut last_end = 0usize;
    let mut seen_descriptor = false;
    let mut inline_layouts = BTreeMap::<String, (usize, usize)>::new();
    let contracts = parse_contracts();
    let callback_aliases = super::build_script_callbacks::declared_aliases();
    let mut field_shapes = BTreeMap::<String, BTreeMap<String, bool>>::new();
    let mut native_field_shapes = BTreeMap::<String, BTreeMap<String, bool>>::new();
    let custom_default_structs: BTreeSet<String> = source
        .lines()
        .map(str::trim)
        .filter_map(|row| row.strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT("))
        .filter_map(|args| args.split(',').next())
        .map(|rust| rust.trim().to_owned())
        .collect();

    for row in source.lines().map(str::trim).filter(|row| !row.is_empty() && !row.starts_with("//"))
    {
        if let Some(args) = row.strip_prefix("RUREAL_SCRIPT_DESCRIPTOR(") {
            let args = args.strip_suffix(')').expect("script descriptor row terminator");
            let fields = split_fields(args);
            let [rust, native, abi, size, align, doc] = fields.as_slice() else {
                panic!("invalid script descriptor row: {row}");
            };
            assert!(current.is_none(), "nested script descriptor: {rust}");
            seen_descriptor = true;
            assert!(matches!(*abi, "class" | "type"), "unknown descriptor ABI family: {abi}");
            let size = size.parse::<usize>().expect("script descriptor size");
            let align = align.parse::<usize>().expect("script descriptor align");
            assert!(size % align == 0, "descriptor {rust} size is not align-multiple");
            descriptors.push_struct(doc, rust, size, align, false, false);
            current = Some(Section::Descriptor {
                rust: (*rust).to_owned(),
                native: (*native).to_owned(),
                size,
                align,
            });
            field_count = 0;
            last_end = 0;
            continue;
        }

        if let Some(args) = row.strip_prefix("RUREAL_SCRIPT_PAYLOAD(") {
            let args = args.strip_suffix(')').expect("script payload row terminator");
            let fields = split_fields(args);
            let [rust, native, size, align, doc] = fields.as_slice() else {
                panic!("invalid script payload row: {row}");
            };
            assert!(current.is_none(), "nested script payload: {rust}");
            assert!(!seen_descriptor, "payload rows must precede descriptor rows: {row}");
            let size = size.parse::<usize>().expect("script payload size");
            let align = align.parse::<usize>().expect("script payload align");
            assert!(size % align == 0, "payload {rust} size is not align-multiple");
            let derive_default = !custom_default_structs.contains(*rust);
            payloads.push_struct(doc, rust, size, align, true, derive_default);
            inline_layouts.insert((*rust).to_owned(), (size, align));
            current = Some(Section::Payload {
                rust: (*rust).to_owned(),
                native: (*native).to_owned(),
                size,
                align,
            });
            field_count = 0;
            last_end = 0;
            continue;
        }

        let field = row
            .strip_prefix("RUREAL_SCRIPT_DESCRIPTOR_FIELD(")
            .or_else(|| row.strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD("))
            .map(|args| (args, false))
            .or_else(|| {
                row.strip_prefix("RUREAL_SCRIPT_PAYLOAD_FIELD_DEFAULT(").map(|args| (args, true))
            });
        if let Some((args, is_default)) = field {
            let args = args.strip_suffix(')').expect("script descriptor/payload field terminator");
            let fields = split_fields(args);
            let (rust, wire, rust_field, native_field, offset, default, doc) = if is_default {
                let [rust, wire, rust_field, native_field, offset, default, doc] =
                    fields.as_slice()
                else {
                    panic!("invalid script payload default field row: {row}");
                };
                assert!(!default.is_empty(), "empty default in {row}");
                (*rust, *wire, *rust_field, *native_field, *offset, Some(*default), *doc)
            } else {
                let [rust, wire, rust_field, native_field, offset, doc] = fields.as_slice() else {
                    panic!("invalid script descriptor field row: {row}");
                };
                (*rust, *wire, *rust_field, *native_field, *offset, None, *doc)
            };
            let Some(section) = current.as_ref() else {
                panic!("script descriptor field outside a section: {row}");
            };
            assert_eq!(rust, section.rust(), "descriptor field owner mismatch: {row}");
            assert_eq!(
                section.native(),
                format!("F{}", section.rust()),
                "native struct name must be F<RustStruct>: {row}"
            );
            assert!(
                !(is_default && section.is_descriptor()),
                "default field inside a descriptor: {row}"
            );
            let offset = offset.parse::<usize>().expect("script descriptor field offset");
            if let Some(alias) = wire.strip_prefix("fn_") {
                assert!(callback_aliases.contains(alias), "unknown script callback key in {row}");
            }
            field_shapes
                .entry((*rust).to_owned())
                .or_default()
                .insert((*rust_field).to_owned(), is_pointer_wire(wire));
            native_field_shapes
                .entry((*rust).to_owned())
                .or_default()
                .insert((*native_field).to_owned(), is_pointer_wire(wire));
            let wire_align = wire_align(wire, &inline_layouts);
            assert!(offset % wire_align == 0, "unaligned field offset in {row}");
            assert!(offset >= last_end, "overlapping field offset in {row}");
            if section.is_descriptor() && field_count == 0 {
                assert_eq!(rust_field, "abi_version", "first field must be abi_version");
                assert_eq!(wire, "int32", "abi_version must be int32");
                assert_eq!(offset, 0, "abi_version must start at offset 0");
            } else if section.is_descriptor() && field_count == 1 {
                assert_eq!(rust_field, "size", "second field must be size");
                assert_eq!(wire, "int32", "size must be int32");
                assert_eq!(offset, 4, "size must start at offset 4");
            }
            last_end = offset + wire_size(wire, &inline_layouts);
            assert!(last_end <= section.size(), "field exceeds declared size: {row}");
            let output = if section.is_descriptor() {
                &mut descriptors
            } else {
                &mut payloads
            };
            let contract = is_pointer_wire(wire).then(|| {
                let contract = contracts
                    .get(&((*rust).to_owned(), (*rust_field).to_owned()))
                    .unwrap_or_else(|| panic!("pointer field has no contract: {row}"));
                contract_doc(contract, wire)
            });
            output.push_field(
                section.rust(),
                rust_field,
                wire,
                offset,
                default,
                doc,
                contract.as_deref(),
            );
            field_count += 1;
            continue;
        }

        let is_end =
            row == "RUREAL_SCRIPT_DESCRIPTOR_END()" || row == "RUREAL_SCRIPT_PAYLOAD_END()";
        if is_end {
            let Some(section) = current.take() else {
                panic!("section end without a section");
            };
            let rust = section.rust().to_owned();
            let minimum_fields = if section.is_descriptor() {
                2
            } else {
                1
            };
            assert!(field_count >= minimum_fields, "section {rust} is missing fields");
            assert!(
                section.size() - last_end < section.align(),
                "section {rust} has excessive trailing padding"
            );
            let output = if section.is_descriptor() {
                &mut descriptors
            } else {
                &mut payloads
            };
            let emit_default = !section.is_descriptor() && custom_default_structs.contains(&rust);
            output.finish_struct(&rust, emit_default);
            continue;
        }

        panic!("unknown script descriptor schema row: {row}");
    }

    assert!(current.is_none(), "unterminated script descriptor section");
    validate_contracts(&contracts, &field_shapes, &native_field_shapes);
    descriptors.extra = pointer_contract_table(&contracts);

    fs::write(out.join("script_descriptors.rs"), descriptors.into_file(SCHEMA))
        .expect("write script descriptor declarations");
    fs::write(out.join("script_payloads.rs"), payloads.into_file(SCHEMA))
        .expect("write script payload declarations");
}
