use std::{
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

const SCHEMA: &str = "forward_frame_abi.inl";
fn rust_type(token: &str, result: bool) -> &'static str {
    match (token, result) {
        ("void", true) => "()",
        ("i32", _) => "i32",
        ("u64", false) => "u64",
        ("ptr", true) => "*mut c_void",
        ("ptr", false) => "*const c_void",
        ("utf8ptrarray", false) => "*const *const c_char",
        ("utf8", false) => "*const c_char",
        ("i32ptr", false) => "*mut i32",
        ("u64ptr", false) => "*mut u64",
        _ => panic!("unsupported forward-frame ABI type: {token}"),
    }
}

fn main() {
    println!("cargo:rerun-if-changed={SCHEMA}");
    let source = fs::read_to_string(SCHEMA).expect("read forward-frame ABI schema");
    let mut rows =
        source.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("//"));
    let header = rows
        .next()
        .and_then(|line| line.strip_prefix("RUREAL_FORWARD_FRAME_BINDER("))
        .and_then(|line| line.strip_suffix(')'))
        .expect("forward-frame ABI binder header");
    let (binder, abi) = header.split_once(',').expect("binder and calling convention");
    let (binder, abi) = (binder.trim(), abi.trim());
    assert_eq!(abi, "c64", "unsupported forward-frame ABI convention");
    let mut generated = format!("const FRAME_BINDER: &str = {binder:?};\n");
    let mut slot_kinds = String::new();
    let mut failure_reasons = String::new();
    let mut seen_failures = std::collections::BTreeMap::<i32, String>::new();

    for row in rows {
        if let Some(failure) = row.strip_prefix("RUREAL_FORWARD_FRAME_FAILURE(") {
            let (name, code) = failure
                .strip_suffix(')')
                .and_then(|failure| failure.split_once(','))
                .expect("forward-frame failure reason row");
            let name = name.trim();
            let code = code.trim().parse::<i32>().expect("forward-frame failure reason code");
            assert!(code < 0, "forward-frame failure reasons must be negative");
            if let Some(other) = seen_failures.insert(code, name.to_string()) {
                panic!("forward-frame failure code {code} is shared by {other} and {name}");
            }
            writeln!(failure_reasons, "        {code} => Some({name:?}),")
                .expect("write to String");
            continue;
        }
        if let Some(kind) = row.strip_prefix("RUREAL_FORWARD_FRAME_SLOT_KIND(") {
            let (name, id) = kind
                .strip_suffix(')')
                .and_then(|kind| kind.split_once(','))
                .expect("forward-frame slot kind row");
            let id = id.trim().parse::<i32>().expect("forward-frame slot kind ID");
            assert!(id > 0, "forward-frame slot kind IDs must be positive");
            writeln!(slot_kinds, "    {} = {id},", name.trim()).expect("write to String");
            continue;
        }
        let fields: Vec<_> = row
            .strip_prefix("RUREAL_FORWARD_FRAME(")
            .and_then(|line| line.strip_suffix(')'))
            .expect("forward-frame ABI binding row")
            .split(',')
            .map(str::trim)
            .collect();
        let [symbol, alias, native, key, result, args @ ..] = fields.as_slice() else {
            panic!("invalid forward-frame ABI binding row: {row}");
        };
        let signature = [*result].into_iter().chain(args.iter().copied());
        let suffix = signature.collect::<Vec<_>>().join("_");
        assert_eq!(
            *key,
            format!("{native}_{suffix}_{abi}"),
            "forward-frame binding key must match the signature"
        );
        let arguments: Vec<_> = args.iter().map(|arg| rust_type(arg, false)).collect();
        let return_type = match rust_type(result, true) {
            "()" => String::new(),
            ty => format!(" -> {ty}"),
        };
        let param_size = arguments
            .iter()
            .map(|arg| format!("core::mem::size_of::<{arg}>()"))
            .collect::<Vec<_>>()
            .join(" + ");
        writeln!(
            generated,
            "pub(crate) type {alias} = unsafe extern \"C\" fn({}){return_type};\n\
             const {symbol}: FrameBinding<{alias}> = FrameBinding {{\n\
                 key: {key:?},\n\
                 param_size: ({param_size}) as i32,\n\
                 signature: core::marker::PhantomData,\n\
             }};\n\
             const _: () = assert!(core::mem::size_of::<{alias}>() == 8);",
            arguments.join(", "),
        )
        .expect("write to String");
    }

    writeln!(
        generated,
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n#[repr(i32)]\npub(crate) enum OwnedSlotKind {{\n{slot_kinds}}}\n\n\
         pub(crate) fn frame_failure_reason(code: i32) -> Option<&'static str> {{\n    match code {{\n{failure_reasons}        _ => None,\n    }}\n}}",
    )
    .expect("write to String");

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out.join("forward_frame_abi.rs"), generated)
        .expect("write forward-frame ABI bindings");

    write_keyed_bindings(&out);
}

// Rows are shared with the native registration macro. The key encodes the
// version, return type, ordered parameters and calling convention.
fn write_keyed_bindings(out: &Path) {
    use std::collections::{BTreeMap, BTreeSet};

    const TYPES: &str = "keyed_binding_types.inl";
    const PUBLISHED_SCHEMAS: &[&str] = &[
        "reflection_bindings_reference_pool.inl",
        "reflection_bindings_host.inl",
        "reflection_bindings_instance_table.inl",
        "reflection_bindings_path.inl",
        "reflection_bindings_structs.inl",
        "reflection_bindings_test.inl",
        "reflection_bindings_ureflection.inl",
    ];
    const SCHEMAS: &[&str] = &[
        "keyed_bindings_freferencepool.inl",
        "keyed_bindings_rsscript.inl",
        "keyed_bindings_rsscript_containers.inl",
        "keyed_bindings_rsscript_delegates.inl",
        "keyed_bindings_rsscript_path.inl",
        "keyed_bindings_rsscript_structs.inl",
        "keyed_bindings_rurealhost.inl",
        "keyed_bindings_ureflection.inl",
        "keyed_bindings_ururealassetmanager.inl",
        "keyed_bindings_ururealasync.inl",
        "keyed_bindings_ururealcoreuobject.inl",
        "keyed_bindings_ururealdatatable.inl",
        "keyed_bindings_ururealeditor.inl",
        "keyed_bindings_ururealfastpath.inl",
        "keyed_bindings_ururealgameplay.inl",
        "keyed_bindings_ururealgameplaytags.inl",
        "keyed_bindings_ururealinput.inl",
        "keyed_bindings_ururealinstancedstruct.inl",
        "keyed_bindings_ururealstringtable.inl",
        "keyed_bindings_ururealsubsystem.inl",
        "keyed_bindings_ururealworldlifecycle.inl",
    ];

    let source = read_schema(TYPES);
    let mut types = BTreeMap::new();
    let mut rust_sizes = String::new();
    for row in schema_rows(&source) {
        let fields = abi_fields(row, "RUREAL_ABI_TYPE");
        let [token, _cpp, rust, size] = fields.as_slice() else {
            panic!("invalid ABI type row: {row}");
        };
        let rust = rust
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .expect("quoted Rust ABI type")
            .replace("\\\"", "\"");
        let size: i32 = size.parse().expect("ABI type size");
        assert!(size >= 0 && (size == 0) == (*token == "Void"), "invalid ABI type size: {row}");
        writeln!(rust_sizes, "    assert!(core::mem::size_of::<{rust}>() == {size});").unwrap();
        assert!(types.insert(*token, (rust, size)).is_none(), "duplicate ABI type {token}");
    }

    let mut modules = BTreeMap::<String, String>::new();
    let mut names = BTreeSet::new();
    let mut binding_pointees = BTreeMap::new();
    let mut keys = BTreeSet::new();
    let mut registration_fields = BTreeSet::new();
    let mut registration_names = BTreeSet::new();
    let mut registration_types = String::new();
    let mut registration_lookups = String::new();
    for &schema in PUBLISHED_SCHEMAS.iter().chain(SCHEMAS) {
        let source = read_schema(schema);
        for row in schema_rows(&source) {
            let (binder, function, key, result, args, published_size, registration_field);
            if PUBLISHED_SCHEMAS.contains(&schema) {
                let fields = abi_fields(row, "RUREAL_PUBLISHED_BINDING");
                let [b, f, k, size, ret, params @ ..] = fields.as_slice() else {
                    panic!("invalid published binding row: {row}");
                };
                (binder, function, key, result, args, published_size, registration_field) = (
                    *b,
                    *f,
                    *k,
                    *ret,
                    params.to_vec(),
                    Some(size.parse::<i32>().expect("published argument bytes")),
                    None,
                );
            } else if row.starts_with("RUREAL_REQUIRED_REGISTRATION(") {
                let fields = abi_fields(row, "RUREAL_REQUIRED_REGISTRATION");
                let [b, f, k, field, ret, params @ ..] = fields.as_slice() else {
                    panic!("invalid required registration row: {row}");
                };
                assert_eq!(*b, "Bind_RsScript", "unexpected registration binder: {row}");
                assert!(
                    registration_fields.insert((*field).to_owned()),
                    "duplicate registration field: {row}"
                );
                (binder, function, key, result, args, published_size, registration_field) =
                    (*b, *f, *k, *ret, params.to_vec(), None, Some(*field));
            } else {
                let fields = abi_fields(row, "RUREAL_KEYED_BINDING");
                let [b, f, k, ret, params @ ..] = fields.as_slice() else {
                    panic!("invalid keyed binding row: {row}");
                };
                (binder, function, key, result, args, published_size, registration_field) =
                    (*b, *f, *k, *ret, params.to_vec(), None, None);
            }
            let key = key
                .strip_prefix('"')
                .and_then(|key| key.strip_suffix('"'))
                .expect("quoted binding key");
            let prefix = format!("{binder}_{function}_v");
            let tail = key
                .strip_prefix(prefix.as_str())
                .unwrap_or_else(|| panic!("binding key has the wrong binder or function: {row}"));
            let (version, encoded) = tail.split_once('_').unwrap_or((tail, ""));
            assert!(
                version.as_bytes().first().is_some_and(|c| matches!(c, b'1'..=b'9'))
                    && version.bytes().all(|c| c.is_ascii_digit())
                    && version.parse::<u32>().is_ok(),
                "invalid binding key version: {row}"
            );
            if published_size.is_none() {
                let signature = [result]
                    .into_iter()
                    .chain(args.iter().copied())
                    .collect::<Vec<_>>()
                    .join("_")
                    .to_ascii_lowercase();
                assert_eq!(
                    encoded,
                    format!("{signature}_c64"),
                    "binding key signature mismatch: {row}"
                );
            }
            assert!(
                names.insert(format!("{binder}.{function}").to_ascii_lowercase()),
                "duplicate binding: {row}"
            );
            assert!(keys.insert(key.to_ascii_lowercase()), "duplicate binding key: {row}");

            let ret = &types.get(result).unwrap_or_else(|| panic!("unknown result type: {row}")).0;
            let pointee =
                args.first().and_then(|token| types.get(*token)?.0.strip_prefix("*const "));
            binding_pointees.insert(format!("{binder}.{function}"), pointee);
            let mut size = 0;
            let args = args
                .iter()
                .map(|arg| {
                    let (rust, width) =
                        types.get(*arg).unwrap_or_else(|| panic!("unknown parameter type: {row}"));
                    assert_ne!(*width, 0, "void parameter: {row}");
                    size += *width;
                    rust.as_str()
                })
                .collect::<Vec<_>>()
                .join(", ");
            if let Some(published_size) = published_size {
                assert_eq!(size, published_size, "published binding argument size mismatch: {row}");
            }
            let ret = if ret == "()" {
                String::new()
            } else {
                format!(" -> {ret}")
            };
            let module = modules.entry(binder.to_owned()).or_default();
            writeln!(
                module,
                "    pub(crate) type {function}Fn = unsafe extern \"C\" fn({args}){ret};\n\
                 \x20   pub(crate) const {function}: KeyedBinding<{function}Fn> = \
                 KeyedBinding::new({binder:?}, {key:?}, {size});",
            )
            .unwrap();
            if let Some(field) = registration_field {
                registration_names.insert(format!("{binder}.{function}"));
                writeln!(registration_types, "    pub {field}: keyed::{binder}::{function}Fn,")
                    .unwrap();
                writeln!(registration_lookups,
                    "        {field}: keyed::{binder}::{function}.resolve_required_registration(host, \"{binder}.{function}\")?,",
                ).unwrap();
            }
        }
    }

    let registration = format!(
        "pub(crate) struct RegistrationBinds {{\n{registration_types}}}\n\n\
         pub(crate) fn resolve_registration(host: &Host) -> Option<RegistrationBinds> {{\n\
         \x20   Some(RegistrationBinds {{\n{registration_lookups}    }})\n}}\n",
    );
    write_binding_policy(out, &binding_pointees, registration_names, &registration);

    let mut generated = format!("const _: () = {{\n{rust_sizes}}};\n");
    for (binder, body) in modules {
        writeln!(generated, "pub(crate) mod {binder} {{\n    use super::*;\n{body}}}").unwrap();
    }
    fs::write(out.join("keyed_bindings.rs"), generated).expect("write keyed bindings");
}

fn write_binding_policy(
    out: &Path,
    bindings: &std::collections::BTreeMap<String, Option<&str>>,
    mut seen: std::collections::BTreeSet<String>,
    registration: &str,
) {
    use std::collections::BTreeSet;

    #[derive(Default)]
    struct Group {
        fields: String,
        probes: String,
        values: String,
        unused: String,
    }

    let (mut startup, mut reflection) = (Group::default(), Group::default());
    let mut fields = BTreeSet::new();
    let source = read_schema("keyed_binding_policy.inl");
    let mut output = registration.to_owned();
    for row in schema_rows(&source) {
        if row.starts_with("RUREAL_REGISTRATION_CONTRACT(") {
            let parts = abi_fields(row, "RUREAL_REGISTRATION_CONTRACT");
            let [policy, binder, function, ownership, pointers, size, alignment, version] =
                parts.as_slice()
            else {
                panic!("invalid registration contract: {row}");
            };
            let name = format!("{binder}.{function}");
            assert!(seen.insert(name.clone()), "duplicate binding policy: {row}");
            let pointee = bindings.get(&name).copied().flatten().unwrap_or_else(|| {
                panic!("contract requires a const pointee in the first argument: {row}")
            });
            let size = size.parse::<usize>().expect("pointee size");
            let alignment = alignment.parse::<usize>().expect("pointee alignment");
            let version = version.parse::<i32>().expect("pointee ABI version");
            assert!(size > 0 && alignment.is_power_of_two(), "invalid pointee layout: {row}");
            writeln!(
                output,
                "const _: () = {{\n    use core::mem::{{align_of, size_of}};\n\
                 \x20   assert!(size_of::<{pointee}>() == {size});\n\
                 \x20   assert!(align_of::<{pointee}>() == {alignment});",
            )
            .unwrap();
            match (*policy, *ownership, *pointers) {
                ("Conditional", "TransferOnSuccess", "NonNullDescriptorAndRelease") => {
                    assert!(version > 0, "missing descriptor ABI version: {row}");
                    writeln!(output,
                        "    assert!(sys::SCRIPT_ABI_VERSION == {version});\n\
                         \x20   assert!(core::mem::offset_of!({pointee}, abi_version) == 0);\n\
                         \x20   assert!(core::mem::offset_of!({pointee}, size) == size_of::<i32>());",
                    ).unwrap();
                }
                ("IndependentOptional", "CopyBeforeReturn", "NullTableOnlyWhenEmpty") => {
                    assert_eq!(version, 0, "borrowed table has no table ABI version: {row}");
                }
                _ => panic!("invalid registration contract policy: {row}"),
            }
            writeln!(output, "}};").unwrap();
            continue;
        }
        let parts = abi_fields(row, "RUREAL_BINDING_POLICY");
        let [policy, binder, function, field] = parts.as_slice() else {
            panic!("invalid binding policy row: {row}");
        };
        let name = format!("{binder}.{function}");
        assert!(bindings.contains_key(&name), "policy names an unknown binding: {row}");
        assert!(seen.insert(name.clone()), "duplicate binding policy: {row}");
        let group = match *policy {
            "StartupRequired" => &mut startup,
            "ReflectionRequired" | "ReflectionOptional" | "ReflectionProbe" => &mut reflection,
            _ => panic!("unknown binding policy: {row}"),
        };
        let binding = format!("keyed::{binder}::{function}");
        if *policy == "ReflectionProbe" {
            assert_eq!(*field, "None", "preflight-only bindings have no slot: {row}");
            writeln!(group.probes, "    probe_required({binding}, host, {name:?}, &mut missing);")
                .unwrap();
            continue;
        }
        assert_ne!(*field, "None", "missing binding field: {row}");
        assert!(fields.insert((*field).to_owned()), "duplicate binding field: {row}");
        let ty = format!("{binding}Fn");
        if *policy == "ReflectionOptional" {
            writeln!(group.fields, "    pub {field}: Option<{ty}>,").unwrap();
            writeln!(group.probes, "    let {field} = probe_optional({binding}, host, {name:?});")
                .unwrap();
            writeln!(group.values, "        {field},").unwrap();
        } else {
            // These bindings gate host capability at preflight time but have no
            // Rust call site yet; keep them required and silence only the field.
            let unused = matches!(
                *field,
                "is_param_array_optional_set"
                    | "is_param_map_value_optional_set"
                    | "is_param_set_element_optional_set"
            );
            let attribute = if unused {
                "#[allow(dead_code)] "
            } else {
                ""
            };
            writeln!(group.fields, "    {attribute}pub {field}: {ty},").unwrap();
            writeln!(
                group.probes,
                "    let {field} = probe_required({binding}, host, {name:?}, &mut missing);"
            )
            .unwrap();
            writeln!(group.values, "        {field}: {field}?,").unwrap();
        }
        writeln!(
            group.unused,
            "            {field}: delegate_test_support::UnusedBinding::unused(),"
        )
        .unwrap();
    }

    for (group, visibility, ty, resolver, error) in [
        (startup, "pub", "Binds", "resolve_startup", "missing or ABI-mismatched bindings:"),
        (
            reflection,
            "pub(crate)",
            "ReflectionBinds",
            "resolve_reflection",
            "reflection bindings unavailable; engine calls disabled:",
        ),
    ] {
        writeln!(output,
            "{visibility} struct {ty} {{\n{fields}}}\n\n\
             fn {resolver}(host: &Host) -> Option<{ty}> {{\n\
             \x20   let mut missing = Vec::new();\n{probes}\
             \x20   if !missing.is_empty() {{\n\
             \x20       host.log(sys::LOG_ERROR, &format!(\"{error} {{}}\", missing.join(\" \")));\n\
             \x20       return None;\n\
             \x20   }}\n\
             \x20   Some({ty} {{\n{values}    }})\n}}",
             fields = group.fields, probes = group.probes, values = group.values,
        ).unwrap();
        if ty == "ReflectionBinds" {
            writeln!(
                output,
                "#[cfg(test)]\nimpl ReflectionBinds {{\n\
                 \x20   pub(crate) fn unused_for_test() -> Self {{\n\
                 \x20       Self {{\n{unused}        }}\n    }}\n}}",
                unused = group.unused,
            )
            .unwrap();
        }
    }
    fs::write(out.join("binding_policy.rs"), output).expect("write binding policy");
}

fn read_schema(schema: &str) -> String {
    println!("cargo:rerun-if-changed={schema}");
    fs::read_to_string(schema).unwrap_or_else(|err| panic!("read {schema}: {err}"))
}

fn schema_rows(source: &str) -> impl Iterator<Item = &str> {
    source.lines().map(str::trim).filter(|row| !row.is_empty() && !row.starts_with("//"))
}

// A type row can contain commas in callback parameter lists or in a Rust
// type string. Ignore those when splitting macro arguments.
fn abi_fields<'a>(row: &'a str, macro_name: &str) -> Vec<&'a str> {
    let body = row
        .strip_prefix(macro_name)
        .and_then(|row| row.strip_prefix('('))
        .and_then(|row| row.strip_suffix(')'))
        .unwrap_or_else(|| panic!("invalid schema row: {row}"));
    let (mut quoted, mut escaped, mut depth, mut start) = (false, false, 0, 0);
    let mut result = Vec::new();
    for (index, ch) in body.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        match ch {
            '"' => quoted = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                result.push(body[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    assert!(depth == 0 && !quoted, "unbalanced schema row: {row}");
    result.push(body[start..].trim());
    result
}
