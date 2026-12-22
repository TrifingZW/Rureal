//! 确定性名称分配。
//!
//! Rust 类型共享同一命名空间，因此类、结构体、枚举统一参与去重；引用既可按
//! UE 完整路径解析，也可按短名解析。短名冲突时按路径排序取首个，保证输入
//! 文件重排不影响输出。

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{ClassDef, EnumDef, StructDef, TypeName};

/// 已分配的 Rust 类型名。
pub(crate) struct TypeNames {
    class_paths: BTreeMap<String, String>,
    class_short: BTreeMap<String, String>,
    struct_paths: BTreeMap<String, String>,
    struct_short: BTreeMap<String, String>,
    enum_paths: BTreeMap<String, String>,
    enum_short: BTreeMap<String, String>,
}

enum Kind {
    Class,
    Struct,
    Enum,
}

impl TypeNames {
    pub(crate) fn build(classes: &[ClassDef], structs: &[StructDef], enums: &[EnumDef]) -> Self {
        let mut entries = Vec::new();
        for class in classes {
            entries.push((
                class.path.to_ascii_lowercase(),
                Kind::Class,
                class.path.clone(),
                class.name.clone(),
                class.metadata_name().map(str::to_string),
            ));
        }
        for structure in structs {
            entries.push((
                structure.path.to_ascii_lowercase(),
                Kind::Struct,
                structure.path.clone(),
                structure.name.clone(),
                structure.metadata_name().map(str::to_string),
            ));
        }
        for enumeration in enums {
            entries.push((
                enumeration.path.to_ascii_lowercase(),
                Kind::Enum,
                enumeration.path.clone(),
                enumeration.name.clone(),
                enumeration.metadata_name().map(str::to_string),
            ));
        }

        entries.sort_by(|left, right| {
            left.0.cmp(&right.0).then_with(|| kind_rank(&left.1).cmp(&kind_rank(&right.1)))
        });

        let mut used = BTreeSet::new();
        let mut names = Self {
            class_paths: BTreeMap::new(),
            class_short: BTreeMap::new(),
            struct_paths: BTreeMap::new(),
            struct_short: BTreeMap::new(),
            enum_paths: BTreeMap::new(),
            enum_short: BTreeMap::new(),
        };

        for (path_key, kind, _path, short, script_name) in entries {
            let candidate = script_name.as_deref().unwrap_or(&short);
            let rust = unique_ident(&sanitize_type_name(candidate), &mut used);
            match kind {
                Kind::Class => {
                    names.class_paths.insert(path_key, rust.clone());
                    names.class_short.entry(short.to_ascii_lowercase()).or_insert(rust.clone());
                    names
                        .class_short
                        .entry(strip_type_prefix(&short).to_ascii_lowercase())
                        .or_insert(rust);
                }
                Kind::Struct => {
                    names.struct_paths.insert(path_key, rust.clone());
                    names.struct_short.entry(short.to_ascii_lowercase()).or_insert(rust.clone());
                    names
                        .struct_short
                        .entry(strip_type_prefix(&short).to_ascii_lowercase())
                        .or_insert(rust);
                }
                Kind::Enum => {
                    names.enum_paths.insert(path_key, rust.clone());
                    names.enum_short.entry(short.to_ascii_lowercase()).or_insert(rust.clone());
                    names
                        .enum_short
                        .entry(strip_type_prefix(&short).to_ascii_lowercase())
                        .or_insert(rust);
                }
            }
        }

        names
    }

    pub(crate) fn class<'a>(&'a self, def: &'a ClassDef) -> &'a str {
        self.class_paths
            .get(&def.path.to_ascii_lowercase())
            .map(String::as_str)
            .unwrap_or(&def.name)
    }

    pub(crate) fn structure<'a>(&'a self, def: &'a StructDef) -> &'a str {
        self.struct_paths
            .get(&def.path.to_ascii_lowercase())
            .map(String::as_str)
            .unwrap_or(&def.name)
    }

    pub(crate) fn enumeration<'a>(&'a self, def: &'a EnumDef) -> &'a str {
        self.enum_paths.get(&def.path.to_ascii_lowercase()).map(String::as_str).unwrap_or(&def.name)
    }

    pub(crate) fn class_by_path(&self, path: &str) -> Option<&str> {
        self.class_paths.get(&path.to_ascii_lowercase()).map(String::as_str)
    }

    /// 按完整路径或短名解析生成类；显式路径必须精确命中，不回退短名。
    pub(crate) fn resolve_class(&self, name: &TypeName) -> Option<&str> {
        if let Some(path) = &name.path {
            return self.class_paths.get(&path.to_ascii_lowercase()).map(String::as_str);
        }
        self.class_short.get(&name.name.to_ascii_lowercase()).map(String::as_str)
    }

    pub(crate) fn resolve_struct(&self, name: &TypeName) -> Option<&str> {
        if let Some(path) = &name.path {
            return self.struct_paths.get(&path.to_ascii_lowercase()).map(String::as_str);
        }
        self.struct_short.get(&name.name.to_ascii_lowercase()).map(String::as_str)
    }

    pub(crate) fn resolve_enum(&self, name: &TypeName) -> Option<&str> {
        if let Some(path) = &name.path {
            return self.enum_paths.get(&path.to_ascii_lowercase()).map(String::as_str);
        }
        self.enum_short.get(&name.name.to_ascii_lowercase()).map(String::as_str)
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
    if output.is_empty() {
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
            module: "Test".to_string(),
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
}
