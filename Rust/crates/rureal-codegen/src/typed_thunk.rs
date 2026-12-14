//! 具体通配适配器的覆盖契约。这里不改写原函数，也不为任何 thunk 放宽普通帧准入。

use crate::model::{
    CallSpace, ClassDef, FUNC_NATIVE, FUNC_STATIC, FunctionDef, FunctionKind, ParamDirection,
    TypeRef,
};

const LIBRARY: &str = "/Script/Rureal.RsTypedThunkLibrary";
const MARKER: &str = "RurealTypedThunk";
const ARRAY_ADD: &str = "/Script/Engine.KismetArrayLibrary::Array_Add";
const ARRAY_ADD_UNIQUE: &str = "/Script/Engine.KismetArrayLibrary::Array_AddUnique";
const ARRAY_FIND: &str = "/Script/Engine.KismetArrayLibrary::Array_Find";
const ARRAY_REMOVE_ITEM: &str = "/Script/Engine.KismetArrayLibrary::Array_RemoveItem";
const MAP_FIND: &str = "/Script/Engine.BlueprintMapLibrary::Map_Find";
const SET_CONTAINS: &str = "/Script/Engine.BlueprintSetLibrary::Set_Contains";

/// 原节点即使在残缺快照中丢失了标记，也不能按其占位属性调用。
fn is_original(class: &ClassDef, function: &FunctionDef) -> bool {
    class.module.eq_ignore_ascii_case("Engine")
        && [ARRAY_ADD, ARRAY_ADD_UNIQUE, ARRAY_FIND, ARRAY_REMOVE_ITEM, MAP_FIND, SET_CONTAINS]
            .iter()
            .any(|source| {
                source.split_once("::").is_some_and(|(owner, name)| {
                    owner.eq_ignore_ascii_case(&class.path)
                        && name.eq_ignore_ascii_case(&function.name)
                })
            })
}

/// 只在普通帧准入和下方具体签名检查均成功后用于生成报告。
pub(crate) fn source(function: &FunctionDef) -> Option<&str> {
    function.metadata.get(MARKER).map(String::as_str)
}

/// 标记是覆盖声明，不是授权。参数名、顺序、方向、叶类型和返回槽均须匹配本库声明。
pub(crate) fn validate(class: &ClassDef, function: &FunctionDef) -> Result<(), String> {
    use ParamDirection::{ConstRef, In, InOut, Out};
    use TypeRef::{Array, Bool, Int32, Map, Set, String as Str};

    if is_original(class, function) {
        return Err("custom-thunk: known UE placeholder requires an explicit typed adapter".into());
    }
    // 残缺快照可能只剩 Wildcard 元数据；JSON 也能同时保留 UE 视为同名的多个键。
    for key in function.metadata.keys() {
        if key.eq_ignore_ascii_case("Wildcard") {
            return Err("wildcard-signature: requires an explicit typed adapter".into());
        }
        if key != MARKER && key.eq_ignore_ascii_case(MARKER) {
            return Err(format!("typed-thunk-adapter: expected exact metadata key '{MARKER}'"));
        }
    }
    // 按 UE 名称语义保留整个库，准入则只认 UHT 导出的精确身份。
    if !class.path.eq_ignore_ascii_case(LIBRARY) && source(function).is_none() {
        return Ok(());
    }
    if class.path != LIBRARY || class.name != "URsTypedThunkLibrary" || class.is_interface {
        return Err(format!("typed-thunk-adapter: only '{LIBRARY}' can declare an adapter"));
    }
    if function.kind != FunctionKind::Static
        || function.callspace != CallSpace::Local
        || function.flags & (FUNC_NATIVE | FUNC_STATIC) != (FUNC_NATIVE | FUNC_STATIC)
    {
        return Err("typed-thunk-adapter: expected a local static native function".into());
    }

    // UE 5.8 UhtStrProperty consumes `const FString&` as an In slot with no reference flags.
    let add_params = |item: TypeRef| {
        vec![("TargetArray", Array(Box::new(item.clone())), InOut), ("NewItem", item, In)]
    };
    let (target, result, params) = match function.name.as_str() {
        "ArrayAddInt" => (ARRAY_ADD, Int32, add_params(Int32)),
        "ArrayAddUniqueInt" => (ARRAY_ADD_UNIQUE, Int32, add_params(Int32)),
        "ArrayAddUniqueString" => (ARRAY_ADD_UNIQUE, Int32, add_params(Str)),
        "ArrayFindInt" => (
            ARRAY_FIND,
            Int32,
            vec![("TargetArray", Array(Box::new(Int32)), ConstRef), ("ItemToFind", Int32, In)],
        ),
        "ArrayRemoveItemInt" => (
            ARRAY_REMOVE_ITEM,
            Bool,
            vec![("TargetArray", Array(Box::new(Int32)), InOut), ("Item", Int32, In)],
        ),
        "MapFindIntString" => (
            MAP_FIND,
            Bool,
            vec![
                ("TargetMap", Map(Box::new(Int32), Box::new(Str)), ConstRef),
                ("Key", Int32, In),
                ("Value", Str, Out),
            ],
        ),
        "SetContainsInt" => (
            SET_CONTAINS,
            Bool,
            vec![("TargetSet", Set(Box::new(Int32)), ConstRef), ("ItemToFind", Int32, In)],
        ),
        _ => return Err("typed-thunk-adapter: unregistered adapter".into()),
    };
    if source(function) != Some(target) {
        return Err(format!("typed-thunk-adapter: expected {MARKER}='{target}'"));
    }
    if function.output.as_ref() != Some(&result) || function.params.len() != params.len() {
        return Err(format!(
            "typed-thunk-adapter: expected {} parameters and a {result:?} return",
            params.len()
        ));
    }
    for (param, (name, ty, direction)) in function.params.iter().zip(params) {
        if param.name != name || param.ty != ty || param.direction != direction {
            return Err(format!("typed-thunk-adapter: expected '{name}' {direction:?} {ty:?}"));
        }
    }
    Ok(())
}
