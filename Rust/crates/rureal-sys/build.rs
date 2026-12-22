//! 从共享清单生成 Rust ABI 声明与常量。

mod build_host_abi;
mod build_script_callbacks;
mod build_script_descriptors;
mod build_type_capabilities;

use std::{collections::BTreeMap, env, fmt::Write as _, fs, path::PathBuf};

struct ScriptTypeRow {
    kind: String,
    constant: String,
    tag: u32,
    reflection: String,
    aliases: String,
}

fn upper_snake(name: &str) -> String {
    let mut output = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_ascii_uppercase() && index > 0 && !output.ends_with('_') {
            output.push('_');
        }
        output.push(character.to_ascii_uppercase());
    }
    output
}

fn main() {
    // Cargo stops tracking the package directory once a build script emits
    // rerun-if-changed, so the generator modules must be listed explicitly.
    for source in [
        "build.rs",
        "build_host_abi.rs",
        "build_script_callbacks.rs",
        "build_script_descriptors.rs",
        "build_type_capabilities.rs",
    ] {
        println!("cargo:rerun-if-changed={source}");
    }
    println!("cargo:rerun-if-changed=capabilities.inl");
    let source = fs::read_to_string("capabilities.inl").expect("read capability schema");
    let mut generated = String::from("// Generated from capabilities.inl.\n");
    let mut seen = BTreeMap::<u32, String>::new();
    for row in
        source.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("//"))
    {
        let fields: Vec<_> = row
            .strip_prefix("RUREAL_CAPABILITY(")
            .and_then(|line| line.strip_suffix(')'))
            .expect("capability row")
            .split(',')
            .map(str::trim)
            .collect();
        let [name, bit, _label] = fields.as_slice() else {
            panic!("invalid capability row: {row}");
        };
        let bit = bit.parse::<u32>().expect("capability bit index");
        assert!(bit < 64, "capability bit index must be below 64");
        if let Some(other) = seen.insert(bit, (*name).to_string()) {
            panic!("capability bit {bit} is shared by {other} and {name}");
        }
        writeln!(generated, "pub const CAPABILITY_{}: u64 = 1 << {bit};", upper_snake(name))
            .expect("write to String");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out.join("capabilities.rs"), generated).expect("write capability constants");

    let script_types = read_script_types();
    let kinds: Vec<String> = script_types.iter().map(|row| row.kind.clone()).collect();
    println!("cargo:rerun-if-changed=type_capabilities.inl");
    let capability_source =
        fs::read_to_string("type_capabilities.inl").expect("read type capability manifest");
    let manifest =
        build_type_capabilities::parse(&capability_source).expect("parse type capability manifest");
    build_type_capabilities::validate_kinds(&manifest, &kinds)
        .expect("validate type capability kinds");
    let masks = build_type_capabilities::masks(&manifest);
    assert_eq!(masks.len(), kinds.len(), "type capability mask table is incomplete");

    build_host_abi::generate(&out);
    build_host_abi::generate_exports(&out);
    build_script_callbacks::generate(&out);
    build_script_descriptors::generate(&out);
    write_type_capabilities(&out, &manifest);
    write_script_types(&out, &script_types, &manifest);
    write_ue_param_directions(&out);
}

fn read_script_types() -> Vec<ScriptTypeRow> {
    println!("cargo:rerun-if-changed=script_types.inl");
    let source = fs::read_to_string("script_types.inl").expect("read script type rules");
    let mut rows = Vec::new();
    let mut seen = BTreeMap::new();
    for row in source.lines().map(str::trim).filter(|row| !row.is_empty() && !row.starts_with("//"))
    {
        let fields: Vec<_> = row
            .strip_prefix("RUREAL_SCRIPT_TYPE(")
            .and_then(|row| row.strip_suffix(')'))
            .expect("script type row")
            .split(',')
            .map(str::trim)
            .collect();
        let [kind, constant, tag, reflection, aliases] = fields.as_slice() else {
            panic!("invalid script type row: {row}");
        };
        let tag = tag.parse::<u32>().expect("script type wire tag");
        assert!(
            tag != 0 && seen.insert(tag, *kind).is_none(),
            "invalid or repeated wire tag: {tag}"
        );
        rows.push(ScriptTypeRow {
            kind: (*kind).to_string(),
            constant: (*constant).to_string(),
            tag,
            reflection: (*reflection).to_string(),
            aliases: (*aliases).to_string(),
        });
    }
    rows
}

fn write_type_capabilities(
    out: &std::path::Path,
    manifest: &build_type_capabilities::TypeCapabilityManifest,
) {
    let mut constants = String::new();
    for capability in &manifest.capabilities {
        writeln!(
            constants,
            "pub const TYPE_CAPABILITY_{}: u16 = 1 << {};",
            upper_snake(&capability.name),
            capability.bit
        )
        .expect("write to String");
    }
    fs::write(
        out.join("type_capabilities.rs"),
        format!(
            "// Generated from type_capabilities.inl.\n\
             {constants}\n\
             impl TypeKind {{\n\
             \x20   /// Probe a capability bit from the shared type capability manifest.\n\
             \x20   pub fn has_capability(self, capability: u16) -> bool {{\n\
             \x20       self.row().traits & capability != 0\n\
             \x20   }}\n\
             }}\n",
        ),
    )
    .expect("write type capabilities");
}

fn write_ue_param_directions(out: &std::path::Path) {
    println!("cargo:rerun-if-changed=ue_param_directions.inl");
    let source =
        fs::read_to_string("ue_param_directions.inl").expect("read UE parameter directions");
    let mut rows = String::new();
    let mut count = 0;
    for row in source.lines().map(str::trim).filter(|row| !row.is_empty() && !row.starts_with("//"))
    {
        let (index, direction) = row
            .strip_prefix("RUREAL_UE_PARAM_DIRECTION(")
            .and_then(|row| row.strip_suffix(')'))
            .and_then(|row| row.split_once(','))
            .expect("UE parameter direction row");
        assert_eq!(index.trim().parse::<usize>().expect("UE parameter flags index"), count);
        let direction = direction.trim();
        assert!(matches!(direction, "in" | "out" | "inout" | "const_ref"));
        writeln!(rows, "    PARAM_DIRECTION_{},", direction.to_ascii_uppercase()).unwrap();
        count += 1;
    }
    assert_eq!(count, 8, "expected every UE parameter flag combination");
    fs::write(
        out.join("ue_param_directions.rs"),
        format!("const UE_PARAM_DIRECTIONS: [u8; 8] = [\n{rows}];\n"),
    )
    .expect("write UE parameter directions");
}

fn write_script_types(
    out: &std::path::Path,
    rows: &[ScriptTypeRow],
    manifest: &build_type_capabilities::TypeCapabilityManifest,
) {
    let mut variants = String::new();
    let mut tags = String::new();
    let mut generated_rows = String::new();
    for row in rows {
        let kind = &row.kind;
        writeln!(variants, "    {kind},").expect("write to String");
        writeln!(tags, "    pub const {}: u32 = {};", row.constant, row.tag)
            .expect("write to String");
        let capability_names =
            manifest.memberships.get(kind).expect("validated type capability membership");
        let traits_expression = if capability_names.is_empty() {
            "0".to_string()
        } else {
            capability_names
                .iter()
                .map(|name| format!("TYPE_CAPABILITY_{}", upper_snake(name)))
                .collect::<Vec<_>>()
                .join(" | ")
        };
        writeln!(
            generated_rows,
            "    TypeRule {{ kind: TypeKind::{kind}, tag: wire_tags::{}, constant: {:?}, reflection: {}, aliases: {}, traits: {} }},",
            row.constant, row.constant, row.reflection, row.aliases, traits_expression
        )
        .expect("write to String");
    }
    fs::write(
        out.join("script_types.rs"),
        format!(
            "/// Semantic class, independent of a descriptor's numeric wire representation.\n\
             #[derive(Clone, Copy, Debug, PartialEq, Eq)]\n\
             pub enum TypeKind {{\n{variants}}}\n\
             pub(crate) mod wire_tags {{\n{tags}}}\n\
             const ROWS: &[TypeRule] = &[\n{generated_rows}];\n",
        ),
    )
    .expect("write script type rules");
}
