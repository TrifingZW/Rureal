//! 确定性名称分配。
//!
//! Rust 类型共享同一命名空间，因此类、结构体、枚举统一参与去重；引用既可按
//! UE 完整路径解析，也可按短名解析。短名冲突时按路径排序取首个，保证输入
//! 文件重排不影响输出。
//!
//! 旧单文件布局按全局唯一 Rust 名分配；P3 工作区布局按 UE 模块作用域分配
//! 模块内原名（不同模块可以各自保留同名类型），跨模块引用由渲染层的限定路径
//! 处理。

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{ClassDef, EnumDef, StructDef, TypeName};

/// 已分配的一个类型名称登记项。
#[derive(Clone, Debug)]
pub(crate) struct TypeNameEntry {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) module: String,
    pub(crate) index: usize,
}

/// 已分配的 Rust 类型名。
pub(crate) struct TypeNames {
    class_paths: BTreeMap<String, TypeNameEntry>,
    struct_paths: BTreeMap<String, TypeNameEntry>,
    enum_paths: BTreeMap<String, TypeNameEntry>,
    class_short: BTreeMap<String, String>,
    struct_short: BTreeMap<String, String>,
    enum_short: BTreeMap<String, String>,
    by_index: Vec<TypeNameEntry>,
    module_idents: BTreeMap<String, String>,
}

enum Kind {
    Class,
    Struct,
    Enum,
}

impl TypeNames {
    pub(crate) fn build(classes: &[ClassDef], structs: &[StructDef], enums: &[EnumDef]) -> Self {
        Self::build_with_scope(classes, structs, enums, &BTreeMap::new(), false)
    }

    /// 按 UE 模块作用域分配名称；不同模块可各自保留同名类型。
    pub(crate) fn build_scoped(
        classes: &[ClassDef],
        structs: &[StructDef],
        enums: &[EnumDef],
        module_idents: &BTreeMap<String, String>,
    ) -> Self {
        Self::build_with_scope(classes, structs, enums, module_idents, true)
    }

    fn build_with_scope(
        classes: &[ClassDef],
        structs: &[StructDef],
        enums: &[EnumDef],
        module_idents: &BTreeMap<String, String>,
        scoped: bool,
    ) -> Self {
        struct EntryInput {
            path_key: String,
            kind: Kind,
            path: String,
            module: String,
            short: String,
            script_name: Option<String>,
        }

        let mut entries = Vec::new();
        for class in classes {
            entries.push(EntryInput {
                path_key: class.path.to_ascii_lowercase(),
                kind: Kind::Class,
                path: class.path.clone(),
                module: class.module.clone(),
                short: class.name.clone(),
                script_name: class.metadata_name().map(str::to_string),
            });
        }
        for structure in structs {
            entries.push(EntryInput {
                path_key: structure.path.to_ascii_lowercase(),
                kind: Kind::Struct,
                path: structure.path.clone(),
                module: structure.module.clone(),
                short: structure.name.clone(),
                script_name: structure.metadata_name().map(str::to_string),
            });
        }
        for enumeration in enums {
            entries.push(EntryInput {
                path_key: enumeration.path.to_ascii_lowercase(),
                kind: Kind::Enum,
                path: enumeration.path.clone(),
                module: enumeration.module.clone(),
                short: enumeration.name.clone(),
                script_name: enumeration.metadata_name().map(str::to_string),
            });
        }

        entries.sort_by(|left, right| {
            left.path_key
                .cmp(&right.path_key)
                .then_with(|| kind_rank(&left.kind).cmp(&kind_rank(&right.kind)))
        });

        let mut used_global = BTreeSet::new();
        let mut used_by_module: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut names = Self {
            class_paths: BTreeMap::new(),
            struct_paths: BTreeMap::new(),
            enum_paths: BTreeMap::new(),
            class_short: BTreeMap::new(),
            struct_short: BTreeMap::new(),
            enum_short: BTreeMap::new(),
            by_index: Vec::with_capacity(entries.len()),
            module_idents: module_idents.clone(),
        };

        for (index, entry) in entries.into_iter().enumerate() {
            let candidate = entry.script_name.as_deref().unwrap_or(&entry.short);
            let sanitized = sanitize_type_name(candidate);
            let rust = if scoped {
                let used = used_by_module.entry(entry.module.clone()).or_default();
                scoped_unique_ident(&sanitized, &entry.path_key, used)
            } else {
                unique_ident(&sanitized, &mut used_global)
            };
            let record = TypeNameEntry {
                path: entry.path.clone(),
                name: rust.clone(),
                module: entry.module.clone(),
                index,
            };
            names.by_index.push(record.clone());
            let path_key = entry.path_key.clone();
            match entry.kind {
                Kind::Class => {
                    names.class_paths.insert(path_key.clone(), record);
                    names
                        .class_short
                        .entry(entry.short.to_ascii_lowercase())
                        .or_insert(path_key.clone());
                    names
                        .class_short
                        .entry(strip_type_prefix(&entry.short).to_ascii_lowercase())
                        .or_insert(path_key);
                }
                Kind::Struct => {
                    names.struct_paths.insert(path_key.clone(), record);
                    names
                        .struct_short
                        .entry(entry.short.to_ascii_lowercase())
                        .or_insert(path_key.clone());
                    names
                        .struct_short
                        .entry(strip_type_prefix(&entry.short).to_ascii_lowercase())
                        .or_insert(path_key);
                }
                Kind::Enum => {
                    names.enum_paths.insert(path_key.clone(), record);
                    names
                        .enum_short
                        .entry(entry.short.to_ascii_lowercase())
                        .or_insert(path_key.clone());
                    names
                        .enum_short
                        .entry(strip_type_prefix(&entry.short).to_ascii_lowercase())
                        .or_insert(path_key);
                }
            }
        }

        names
    }

    pub(crate) fn class<'a>(&'a self, def: &'a ClassDef) -> &'a str {
        self.class_paths
            .get(&def.path.to_ascii_lowercase())
            .map(|entry| entry.name.as_str())
            .unwrap_or(&def.name)
    }

    pub(crate) fn structure<'a>(&'a self, def: &'a StructDef) -> &'a str {
        self.struct_paths
            .get(&def.path.to_ascii_lowercase())
            .map(|entry| entry.name.as_str())
            .unwrap_or(&def.name)
    }

    pub(crate) fn enumeration<'a>(&'a self, def: &'a EnumDef) -> &'a str {
        self.enum_paths
            .get(&def.path.to_ascii_lowercase())
            .map(|entry| entry.name.as_str())
            .unwrap_or(&def.name)
    }

    pub(crate) fn class_by_path(&self, path: &str) -> Option<&str> {
        self.class_paths.get(&path.to_ascii_lowercase()).map(|entry| entry.name.as_str())
    }

    fn class_entry(&self, name: &TypeName) -> Option<&TypeNameEntry> {
        match &name.path {
            Some(path) => self.class_paths.get(&path.to_ascii_lowercase()),
            None => self
                .class_short
                .get(&name.name.to_ascii_lowercase())
                .and_then(|key| self.class_paths.get(key)),
        }
    }

    fn struct_entry(&self, name: &TypeName) -> Option<&TypeNameEntry> {
        match &name.path {
            Some(path) => self.struct_paths.get(&path.to_ascii_lowercase()),
            None => self
                .struct_short
                .get(&name.name.to_ascii_lowercase())
                .and_then(|key| self.struct_paths.get(key)),
        }
    }

    fn enum_entry(&self, name: &TypeName) -> Option<&TypeNameEntry> {
        match &name.path {
            Some(path) => self.enum_paths.get(&path.to_ascii_lowercase()),
            None => self
                .enum_short
                .get(&name.name.to_ascii_lowercase())
                .and_then(|key| self.enum_paths.get(key)),
        }
    }

    /// 按完整路径或短名解析生成类；显式路径必须精确命中，不回退短名。
    #[cfg(test)]
    pub(crate) fn resolve_class(&self, name: &TypeName) -> Option<&str> {
        self.class_entry(name).map(|entry| entry.name.as_str())
    }

    pub(crate) fn class_entry_for(&self, name: &TypeName) -> Option<&TypeNameEntry> {
        self.class_entry(name)
    }

    pub(crate) fn struct_entry_for(&self, name: &TypeName) -> Option<&TypeNameEntry> {
        self.struct_entry(name)
    }

    pub(crate) fn enum_entry_for(&self, name: &TypeName) -> Option<&TypeNameEntry> {
        self.enum_entry(name)
    }

    pub(crate) fn entries_by_index(&self) -> &[TypeNameEntry] {
        &self.by_index
    }

    pub(crate) fn index_for_path(&self, path: &str) -> Option<usize> {
        let key = path.to_ascii_lowercase();
        self.class_paths
            .get(&key)
            .or_else(|| self.struct_paths.get(&key))
            .or_else(|| self.enum_paths.get(&key))
            .map(|entry| entry.index)
    }

    pub(crate) fn module_ident(&self, module: &str) -> Option<&str> {
        self.module_idents.get(module).map(String::as_str)
    }
}

fn kind_rank(kind: &Kind) -> u8 {
    match kind {
        Kind::Class => 0,
        Kind::Struct => 1,
        Kind::Enum => 2,
    }
}

/// 兼容 UE 的布尔属性前缀：`bIsActive` -> `IsActive`。
pub(crate) fn strip_bool_prefix(name: &str) -> &str {
    let Some(rest) = name.strip_prefix('b') else {
        return name;
    };
    if rest.starts_with(|character: char| character.is_ascii_uppercase()) {
        rest
    } else {
        name
    }
}

/// 移除生成函数名中的蓝图前缀。
pub(crate) fn strip_function_prefix(name: &str) -> &str {
    name.strip_prefix("K2_").unwrap_or(name)
}

/// 移除 UE 类型前缀，仅用于生成 helper/访问器名称；公开类型名保持原样，
/// 以免破坏 `rureal-engine` 对 `FVector` 等镜像类型的既有引用。
pub(crate) fn strip_type_prefix(name: &str) -> &str {
    let mut characters = name.chars();
    match characters.next() {
        Some(first)
            if matches!(first, 'U' | 'A' | 'F' | 'E')
                && characters.next().is_some_and(|next| next.is_ascii_uppercase()) =>
        {
            &name[first.len_utf8()..]
        }
        _ => name,
    }
}

fn sanitize_type_name(name: &str) -> String {
    let mut output = String::with_capacity(name.len());
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || character == '_' {
            output.push(character);
        } else {
            output.push('_');
        }
    }
    if output.is_empty() {
        output.push('_');
    }
    output
}

/// Allocate an escaped Rust identifier that is unused in the supplied scope.
pub(crate) fn unique_ident(name: &str, used: &mut BTreeSet<String>) -> String {
    let base = rust_ident(name);
    if used.insert(base.clone()) {
        return base;
    }

    let stem = base.strip_prefix("r#").unwrap_or(&base);
    for suffix in 2usize.. {
        let candidate = format!("{stem}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!("identifier suffixes exhausted")
}

/// 模块作用域内的稳定消歧：按完整 UE 路径生成稳定后缀，不依赖遍历顺序。
fn scoped_unique_ident(name: &str, path_key: &str, used: &mut BTreeSet<String>) -> String {
    let base = rust_ident(name);
    if used.insert(base.clone()) {
        return base;
    }
    let stem = base.strip_prefix("r#").unwrap_or(&base);
    let suffix = stable_suffix(path_key);
    let mut candidate = format!("{stem}_{suffix}");
    let mut index = 2usize;
    while !used.insert(candidate.clone()) {
        candidate = format!("{stem}_{suffix}_{index}");
        index += 1;
    }
    candidate
}

/// 稳定 FNV-1a 32 位后缀（8 位小写十六进制）。
pub(crate) fn stable_suffix(text: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", (hash & 0xffff_ffff) as u32)
}

pub(crate) fn rust_ident(name: &str) -> String {
    const KEYWORDS: &[&str] = &[
        "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do",
        "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in",
        "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
        "return", "static", "struct", "trait", "true", "try", "type", "typeof", "union", "unsafe",
        "unsized", "use", "virtual", "where", "while", "yield",
    ];

    if name.is_empty() {
        return "field".to_string();
    }
    if matches!(name, "self" | "Self" | "super" | "crate" | "_") {
        return format!("{name}_");
    }
    if KEYWORDS.contains(&name) {
        return format!("r#{name}");
    }

    // UE 名称通常是合法 C++ 标识符；此处的清洗仅防御异常导出。
    if name.chars().all(|character| character.is_ascii_alphanumeric() || character == '_')
        && !name.starts_with(|character: char| character.is_ascii_digit())
    {
        return name.to_string();
    }

    let mut output = String::with_capacity(name.len() + 1);
    if name.starts_with(|character: char| character.is_ascii_digit()) {
        output.push('_');
    }
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || character == '_' {
            output.push(character);
        } else {
            output.push('_');
        }
    }
    if output.is_empty() || output == "_" {
        "field".to_string()
    } else {
        output
    }
}

pub(crate) fn snake_case(name: &str) -> String {
    let mut output = String::new();
    let mut previous_is_lower = false;

    for character in name.chars() {
        if character == '_' {
            output.push('_');
            previous_is_lower = false;
            continue;
        }

        if character.is_ascii_uppercase() {
            if previous_is_lower {
                output.push('_');
            }
            output.push(character.to_ascii_lowercase());
            previous_is_lower = false;
        } else {
            output.push(character);
            previous_is_lower = character.is_ascii_lowercase() || character.is_ascii_digit();
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TypeName;

    fn class(name: &str, path: &str) -> ClassDef {
        ClassDef {
            name: name.to_string(),
            path: path.to_string(),
            module: path
                .strip_prefix("/Script/")
                .and_then(|rest| rest.split_once('.'))
                .map(|(module, _)| module.to_string())
                .unwrap_or_else(|| "Test".to_string()),
            rust_name: None,
            super_path: None,
            interfaces: Vec::new(),
            is_interface: false,
            functions: Vec::new(),
            properties: Vec::new(),
            flags: 0,
            metadata: BTreeMap::new(),
        }
    }

    #[test]
    fn escapes_keywords_and_invalid_identifiers() {
        assert_eq!(rust_ident("type"), "r#type");
        assert_eq!(rust_ident("self"), "self_");
        assert_eq!(rust_ident("nine-fingered"), "nine_fingered");
        assert_eq!(rust_ident("9lives"), "_9lives");
    }

    #[test]
    fn strips_only_conventional_prefixes() {
        assert_eq!(strip_bool_prefix("bIsActive"), "IsActive");
        assert_eq!(strip_bool_prefix("blue"), "blue");
        assert_eq!(strip_function_prefix("K2_GetName"), "GetName");
        assert_eq!(strip_function_prefix("GetName"), "GetName");
        assert_eq!(strip_type_prefix("UMyInterface"), "MyInterface");
        assert_eq!(strip_type_prefix("FVector"), "Vector");
        assert_eq!(strip_type_prefix("EKind"), "Kind");
        assert_eq!(strip_type_prefix("UObject"), "Object");
        assert_eq!(strip_type_prefix("user"), "user");
    }

    /// Same-name types get deterministic suffixes and path references stay exact.
    #[test]
    fn same_name_types_get_suffixes() {
        let names = TypeNames::build(
            &[class("UTest", "/Script/Second.Test"), class("UTest", "/Script/First.Test")],
            &[],
            &[],
        );
        assert_eq!(names.class_by_path("/Script/First.Test"), Some("UTest"));
        assert_eq!(names.class_by_path("/Script/Second.Test"), Some("UTest_2"));
        assert_eq!(
            names.resolve_class(&TypeName::from_path("/Script/Second.Test")),
            Some("UTest_2")
        );
        // Short references pick the lexicographically first path.
        assert_eq!(names.resolve_class(&TypeName::from_short("UTest")), Some("UTest"));
        // Explicit paths must not fall back to another module's same-named type.
        assert_eq!(names.resolve_class(&TypeName::from_path("/Script/Other.Test")), None);
    }

    /// Input order must not change allocation.
    #[test]
    fn allocation_is_independent_of_input_order() {
        let first = TypeNames::build(
            &[class("UTest", "/Script/Second.Test"), class("UTest", "/Script/First.Test")],
            &[],
            &[],
        );
        let second = TypeNames::build(
            &[class("UTest", "/Script/First.Test"), class("UTest", "/Script/Second.Test")],
            &[],
            &[],
        );
        assert_eq!(
            first.class_by_path("/Script/Second.Test"),
            second.class_by_path("/Script/Second.Test")
        );
    }

    #[test]
    fn scoped_names_keep_original_names_in_separate_modules() {
        let module_idents = BTreeMap::from([
            ("First".to_string(), "first".to_string()),
            ("Second".to_string(), "second".to_string()),
        ]);
        let names = TypeNames::build_scoped(
            &[class("UThing", "/Script/Second.Thing"), class("UThing", "/Script/First.Thing")],
            &[],
            &[],
            &module_idents,
        );
        assert_eq!(names.class_by_path("/Script/First.Thing"), Some("UThing"));
        assert_eq!(names.class_by_path("/Script/Second.Thing"), Some("UThing"));
        assert_eq!(
            names.class_entry_for(&TypeName::from_path("/Script/Second.Thing")).unwrap().module,
            "Second"
        );
    }

    #[test]
    fn scoped_names_disambiguate_within_one_module_by_path() {
        let module_idents = BTreeMap::from([("First".to_string(), "first".to_string())]);
        let first = TypeNames::build_scoped(
            &[class("UThing", "/Script/First.B"), class("UThing", "/Script/First.A")],
            &[],
            &[],
            &module_idents,
        );
        let second = TypeNames::build_scoped(
            &[class("UThing", "/Script/First.A"), class("UThing", "/Script/First.B")],
            &[],
            &[],
            &module_idents,
        );
        let name_a = first.class_by_path("/Script/First.A").unwrap();
        assert_eq!(name_a, second.class_by_path("/Script/First.A").unwrap());
        assert_eq!(name_a, "UThing");
        assert_ne!(first.class_by_path("/Script/First.B"), Some(name_a));
        assert_eq!(first.class_by_path("/Script/First.B"), second.class_by_path("/Script/First.B"));
    }

    #[test]
    fn identifiers_are_never_bare_placeholders() {
        assert_eq!(rust_ident("é"), "field");
        assert_eq!(rust_ident("---"), "___");
        assert_eq!(rust_ident("type"), "r#type");
        assert_eq!(rust_ident("_type"), "_type");
        assert_eq!(rust_ident("1st"), "_1st");
    }
}
