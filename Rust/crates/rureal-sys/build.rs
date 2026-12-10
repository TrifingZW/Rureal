//! 从共享清单生成 Rust ABI 声明与常量。

mod build_host_abi;
mod build_script_callbacks;
mod build_script_descriptors;

use std::{collections::BTreeMap, env, fmt::Write as _, fs, path::PathBuf};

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
    build_host_abi::generate(&out);
    build_host_abi::generate_exports(&out);
    build_script_callbacks::generate(&out);
    build_script_descriptors::generate(&out);
    write_script_types(&out);
    write_ue_param_directions(&out);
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

fn write_script_types(out: &std::path::Path) {
    println!("cargo:rerun-if-changed=script_types.inl");
    let source = fs::read_to_string("script_types.inl").expect("read script type rules");
    let mut variants = String::new();
    let mut tags = String::new();
    let mut rows = String::new();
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
        let [kind, constant, tag, reflection, aliases, traits] = fields.as_slice() else {
            panic!("invalid script type row: {row}");
        };
        let tag = tag.parse::<u32>().expect("script type wire tag");
        assert!(
            tag != 0 && seen.insert(tag, *kind).is_none(),
            "invalid or repeated wire tag: {tag}"
        );
        writeln!(variants, "    {kind},").unwrap();
        writeln!(tags, "    pub const {constant}: u32 = {tag};").unwrap();
        writeln!(rows, "    TypeRule {{ kind: TypeKind::{kind}, tag: wire_tags::{constant}, constant: {constant:?}, reflection: {reflection}, aliases: {aliases}, traits: {traits} }},").unwrap();
    }
    fs::write(
        out.join("script_types.rs"),
        format!(
            "/// Semantic class, independent of a descriptor's numeric wire representation.\n\
             #[derive(Clone, Copy, Debug, PartialEq, Eq)]\n\
             pub enum TypeKind {{\n{variants}}}\n\
             pub(crate) mod wire_tags {{\n{tags}}}\n\
             const ROWS: &[TypeRule] = &[\n{rows}];\n",
        ),
    )
    .expect("write script type rules");
}
