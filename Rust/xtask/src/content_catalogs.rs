use super::{GENERATED_HEADER, snapshot_rows, symbol, valid_object_path};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

struct StringTable<'a> {
    id: &'a str,
    keys: BTreeMap<String, String>,
}

// Only the TSV delimiters and backslash are escaped; the decoded key keeps its exact spelling.
fn decode_key(encoded: &str) -> Option<String> {
    let mut key = String::with_capacity(encoded.len());
    let mut chars = encoded.chars();
    while let Some(c) = chars.next() {
        key.push(match c {
            '\\' => match chars.next()? {
                '\\' => '\\',
                't' => '\t',
                'r' => '\r',
                'n' => '\n',
                _ => return None,
            },
            '\0' | '\r' | '\n' | '\t' => return None,
            c => c,
        });
    }
    (!key.is_empty()).then_some(key)
}

fn table_module(id: &str) -> String {
    symbol("table_", id.trim_start_matches('/')).to_ascii_lowercase()
}

pub(super) fn render_string_tables(input: &str) -> Result<String, String> {
    let lines = snapshot_rows(input, "rureal-string-tables\t1", "rureal-string-tables v1")?;
    let mut tables = BTreeMap::new();
    let mut pending = Vec::new();
    for (offset, row) in lines.enumerate() {
        let line = offset + 2;
        let mut fields = row.split('\t');
        match (fields.next(), fields.next(), fields.next(), fields.next()) {
            (Some("table"), Some(id), None, None) if valid_object_path(id) => {
                let module = table_module(id);
                if let Some(StringTable {
                    id: other,
                    ..
                }) = tables.get(&module)
                {
                    return Err(format!(
                        "line {line}: String Table {id:?} conflicts with {other:?} at Rust module {module}"
                    ));
                }
                tables.insert(
                    module,
                    StringTable {
                        id,
                        keys: BTreeMap::new(),
                    },
                );
            }
            (Some("key"), Some(id), Some(encoded), None) if valid_object_path(id) => {
                let key = decode_key(encoded)
                    .ok_or_else(|| format!("line {line}: invalid String Table key or escape"))?;
                pending.push((line, id, key));
            }
            _ => return Err(format!("line {line}: invalid String Table record or object path")),
        }
    }
    for (line, id, key) in pending {
        let table = tables
            .get_mut(&table_module(id))
            .filter(|table| table.id == id)
            .ok_or_else(|| format!("line {line}: key {key:?} has no matching table {id:?}"))?;
        let constant = symbol("KEY_", &key);
        if let Some(other) = table.keys.get(&constant) {
            return Err(format!(
                "line {line}: key {key:?} in {id:?} conflicts with {other:?} at Rust constant {constant}"
            ));
        }
        table.keys.insert(constant, key);
    }

    let mut output = String::from(GENERATED_HEADER);
    output.push_str(concat!(
        "pub mod string_tables {\n",
        "    /// Asset-backed table ID, suitable for looking up localized text at runtime.\n",
        "    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]\n",
        "    pub struct StringTableId(pub &'static str);\n",
        "    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]\n",
        "    pub struct StringTableKey {\n",
        "        pub table: StringTableId,\n",
        "        pub key: &'static str,\n",
        "    }\n",
    ));
    for (module, table) in tables {
        writeln!(output, "    pub mod {module} {{").unwrap();
        writeln!(
            output,
            "        pub const TABLE: super::StringTableId = super::StringTableId({:?});",
            table.id
        )
        .unwrap();
        for (constant, key) in table.keys {
            writeln!(output, "        pub const {constant}: super::StringTableKey = super::StringTableKey {{ table: TABLE, key: {key:?} }};").unwrap();
        }
        output.push_str("    }\n");
    }
    output.push_str("}\n");
    Ok(output)
}

fn collision_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && !name.eq_ignore_ascii_case("none")
        && !name.chars().any(char::is_control)
}

fn collision_index(index: &str) -> Option<u8> {
    // UE 5.8 has 64 usable channel slots and 64 slots per query enum; sentinels are not IDs.
    // Reject leading zeros so a hand-edited snapshot cannot disagree with the canonical
    // exporter spelling that the editor and cooked probe both check.
    if index.is_empty()
        || (index.len() > 1 && index.starts_with('0'))
        || !index.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    index.parse::<u8>().ok().filter(|&value| value < 64)
}

pub(super) fn render_collision(input: &str) -> Result<String, String> {
    let lines = snapshot_rows(input, "rureal-collision\t1", "rureal-collision v1")?;
    let mut channels = BTreeMap::<String, (&str, u8, &str, u8)>::new();
    let mut profiles = BTreeMap::new();
    let mut channel_slots = BTreeSet::new();
    let mut query_slots = BTreeSet::new();
    for (offset, row) in lines.enumerate() {
        let line = offset + 2;
        let mut fields = row.split('\t');
        match (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) {
            (
                Some("channel"),
                Some(name),
                Some(index),
                Some(kind @ ("object" | "trace")),
                Some(query),
                None,
            ) if collision_name(name) => {
                let index = collision_index(index)
                    .ok_or_else(|| format!("line {line}: invalid collision channel index"))?;
                let query = collision_index(query)
                    .ok_or_else(|| format!("line {line}: invalid collision query index"))?;
                let constant = symbol("CHANNEL_", name);
                if let Some((other, ..)) = channels.get(&constant) {
                    return Err(format!(
                        "line {line}: collision channel {name:?} conflicts with {other:?} at Rust constant {constant}"
                    ));
                }
                if !channel_slots.insert(index) || !query_slots.insert((kind, query)) {
                    return Err(format!(
                        "line {line}: duplicate collision channel or {kind} query slot"
                    ));
                }
                channels.insert(constant, (name, index, kind, query));
            }
            (Some("profile"), Some(name), None, None, None, None) if collision_name(name) => {
                let constant = symbol("PROFILE_", name);
                if let Some(other) = profiles.insert(constant.clone(), name) {
                    return Err(format!(
                        "line {line}: collision profile {name:?} conflicts with {other:?} at Rust constant {constant}"
                    ));
                }
            }
            _ => return Err(format!("line {line}: invalid collision record")),
        }
    }

    let mut output = String::from(GENERATED_HEADER);
    output.push_str(concat!(
        "pub mod collision {\n",
        "    /// A zero-based query enum index from the exported config, not a channel slot.\n",
        "    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]\n",
        "    pub enum CollisionQuery { Object(u8), Trace(u8) }\n",
        "    /// Resolved project mapping. Regenerate when collision settings change.\n",
        "    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]\n",
        "    pub struct CollisionChannel {\n",
        "        pub name: &'static str,\n",
        "        pub channel: u8,\n",
        "        pub query: CollisionQuery,\n",
        "    }\n",
        "    /// A profile name to resolve against Unreal's runtime collision settings.\n",
        "    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]\n",
        "    pub struct CollisionProfileId(pub &'static str);\n",
    ));
    for (constant, (name, index, kind, query)) in channels {
        let variant = if kind == "object" {
            "Object"
        } else {
            "Trace"
        };
        writeln!(output, "    pub const {constant}: CollisionChannel = CollisionChannel {{ name: {name:?}, channel: {index}, query: CollisionQuery::{variant}({query}) }};").unwrap();
    }
    for (constant, name) in profiles {
        writeln!(
            output,
            "    pub const {constant}: CollisionProfileId = CollisionProfileId({name:?});"
        )
        .unwrap();
    }
    output.push_str("}\n");
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collision_slots_require_canonical_decimal() {
        for slot in ["", "00", "01", "+1", "-1", "64", " 1", "1 "] {
            let input = format!("rureal-collision\t1\nchannel\tA\t{slot}\tobject\t0\n");
            let error = render_collision(&input).unwrap_err();
            assert!(
                error.contains("invalid collision channel index"),
                "slot {slot:?} produced {error}"
            );
        }
    }

    #[test]
    fn object_and_trace_query_spaces_are_independent_but_each_is_unique() {
        let shared = concat!(
            "rureal-collision\t1\n",
            "channel\tA\t1\tobject\t3\n",
            "channel\tB\t2\ttrace\t3\n",
        );
        assert!(render_collision(shared).unwrap().contains("CHANNEL_B"));

        let duplicate = concat!(
            "rureal-collision\t1\n",
            "channel\tA\t1\tobject\t3\n",
            "channel\tB\t2\tobject\t3\n",
        );
        assert!(
            render_collision(duplicate)
                .unwrap_err()
                .contains("duplicate collision channel or object query slot")
        );
    }

    #[test]
    fn string_table_keys_reject_empty_and_unknown_escapes() {
        let empty = "rureal-string-tables\t1\nkey\t/Game/A.A\t\n";
        assert!(render_string_tables(empty).unwrap_err().contains("invalid String Table key"));
        let unknown = "rureal-string-tables\t1\nkey\t/Game/A.A\tBad\\q\n";
        assert!(render_string_tables(unknown).unwrap_err().contains("invalid String Table key"));
    }

    #[test]
    fn string_table_paths_must_be_top_level_object_paths() {
        for path in ["/Game/A.A:Subobject", "/Game//A.A", "Game/A.A", "/Game/A"] {
            let input = format!("rureal-string-tables\t1\ntable\t{path}\n");
            let error = render_string_tables(&input).unwrap_err();
            assert!(
                error.contains("invalid String Table record or object path"),
                "path {path:?} produced {error}"
            );
        }
    }
}
