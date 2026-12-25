//! `FSoftObjectPath` 的反射包装。
//!
//! 引擎以顶层资产路径与可选子对象路径表示软引用；本类型按字段名称同步，并
//! 提供文本往返与同步解析。

use core::ffi::c_char;
use core::fmt;
use std::ffi::CString;

use rureal_sys as sys;

use crate::ObjectPtr;
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::script::asset_path::FTopLevelAssetPath;
use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::structure::ScriptStructInfo;
use crate::script::value::{OwnedScriptValue, Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FSoftObjectPath`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FSoftObjectPath {
    asset_path: FTopLevelAssetPath,
    sub_path: String,
}

impl FSoftObjectPath {
    /// 空软引用路径。
    pub fn new() -> Self {
        Self {
            asset_path: FTopLevelAssetPath::default(),
            sub_path: String::new(),
        }
    }

    /// 由顶层资产路径与子对象路径构造。
    pub fn from_asset_path(asset_path: FTopLevelAssetPath, sub_path: impl Into<String>) -> Self {
        Self {
            asset_path,
            sub_path: sub_path.into(),
        }
    }

    /// 解析 `/Package/Path.Asset[:SubPath]` 文本。
    pub fn parse(value: &str) -> Option<Self> {
        if value.is_empty() {
            return Some(Self::new());
        }

        let (asset_text, sub_path) = match value.split_once(':') {
            Some((asset, sub)) => (asset, sub.to_string()),
            None => (value, String::new()),
        };
        Some(Self::from_asset_path(FTopLevelAssetPath::parse(asset_text)?, sub_path))
    }

    /// 顶层资产路径。
    pub fn asset_path(&self) -> &FTopLevelAssetPath {
        &self.asset_path
    }

    /// 子对象路径。
    pub fn sub_path(&self) -> &str {
        &self.sub_path
    }

    /// 是否为空路径。
    pub fn is_null(&self) -> bool {
        self.asset_path.is_empty()
    }

    /// 是否指向顶层资产（无子对象）。
    pub fn is_asset(&self) -> bool {
        self.asset_path.is_valid() && self.sub_path.is_empty()
    }

    /// 是否指向子对象。
    pub fn is_subobject(&self) -> bool {
        self.asset_path.is_valid() && !self.sub_path.is_empty()
    }

    /// 是否非空。
    pub fn is_valid(&self) -> bool {
        !self.is_null()
    }

    /// 同步加载路径指向的对象；兼容包装，内部保留具体错误分类。
    pub fn resolve_object(&self) -> Option<ObjectPtr> {
        self.try_resolve_object().ok()
    }

    /// 同步加载路径指向的对象，保留路径校验、绑定和解析错误。
    pub(crate) fn try_resolve_object(&self) -> ScriptResult<ObjectPtr> {
        let target = format!("soft object path '{self}'");
        if self.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("soft object path is empty")
                .with_target(target, "resolve_object"));
        }
        ObjectPtr::try_load(&self.to_string())
            .map_err(|error| error.with_target(target, "resolve_object"))
    }

    /// 同步加载路径指向的类；兼容包装，内部保留具体错误分类。
    pub fn resolve_class(&self) -> Option<ObjectPtr> {
        self.try_resolve_class().ok()
    }

    /// 同步加载路径指向的类，保留路径校验、绑定和解析错误。
    pub(crate) fn try_resolve_class(&self) -> ScriptResult<ObjectPtr> {
        let target = format!("soft class path '{self}'");
        if self.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("soft class path is empty")
                .with_target(target, "resolve_class"));
        }
        ObjectPtr::try_load_class(&self.to_string())
            .map_err(|error| error.with_target(target, "resolve_class"))
    }
}

impl fmt::Display for FSoftObjectPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.asset_path.is_empty() {
            return Ok(());
        }

        write!(formatter, "{}", self.asset_path)?;
        if !self.sub_path.is_empty() {
            write!(formatter, ":{}", self.sub_path)?;
        }
        Ok(())
    }
}

impl fmt::Debug for FSoftObjectPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FSoftObjectPath").field(&self.to_string()).finish()
    }
}

impl From<&str> for FSoftObjectPath {
    fn from(value: &str) -> Self {
        Self::parse(value).unwrap_or_default()
    }
}

impl StructSync for FSoftObjectPath {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.asset_path = dynamic::read_field(object_id, property_name, "AssetPath");
        self.sub_path = dynamic::read_field(object_id, property_name, "SubPathString");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(asset_path) =
            dynamic::try_read_field::<FTopLevelAssetPath>(object_id, property_name, "AssetPath")
        else {
            return false;
        };
        let Some(sub_path) =
            dynamic::try_read_field::<String>(object_id, property_name, "SubPathString")
        else {
            return false;
        };
        self.asset_path = asset_path;
        self.sub_path = sub_path;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "AssetPath", &self.asset_path);
        dynamic::write_field(object_id, property_name, "SubPathString", &self.sub_path);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_string(
            object_id,
            property_name,
            "AssetPath.PackageName",
            sys::SCRIPT_TYPE_NAME,
            self.asset_path.package_name().as_str(),
        ) && dynamic::try_write_field_string(
            object_id,
            property_name,
            "AssetPath.AssetName",
            sys::SCRIPT_TYPE_NAME,
            self.asset_path.asset_name().as_str(),
        ) && dynamic::try_write_field_string(
            object_id,
            property_name,
            "SubPathString",
            sys::SCRIPT_TYPE_STRING,
            &self.sub_path,
        )
    }
}

impl RurealValue for FSoftObjectPath {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            asset_path: FTopLevelAssetPath::read_property(object_id, &path.with_field("AssetPath")),
            sub_path: String::read_property(object_id, &path.with_field("SubPathString")),
        }
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self {
            asset_path: FTopLevelAssetPath::try_read_property(
                object_id,
                &path.with_field("AssetPath"),
            )?,
            sub_path: String::try_read_property(object_id, &path.with_field("SubPathString"))?,
        })
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.asset_path.write_property(object_id, &path.with_field("AssetPath"));
        self.sub_path.write_property(object_id, &path.with_field("SubPathString"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("AssetPath", |encoder| encoder.value(&self.asset_path))
                && encoder.field("SubPathString", |encoder| {
                    // The reflected member is FUtf8String even though the Rust mirror uses String.
                    encoder.leaf(OwnedScriptValue::text(
                        sys::SCRIPT_TYPE_UTF8_STRING,
                        CString::new(self.sub_path.as_str()).ok(),
                    ))
                })
        })
    }
}

impl ScriptStructInfo for FSoftObjectPath {
    const ENGINE_NAME: &'static str = "SoftObjectPath";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.SoftObjectPath";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.SoftObjectPath".as_ptr();
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use core::ffi::c_void;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};

    thread_local! {
        static LOADED_OBJECT: Cell<usize> = const { Cell::new(0) };
        static LOADED_CLASS: Cell<usize> = const { Cell::new(0) };
    }

    unsafe extern "C" fn mock_load_object(_: *const c_char) -> *mut c_void {
        LOADED_OBJECT.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn mock_load_class(_: *const c_char) -> *mut c_void {
        LOADED_CLASS.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn mock_object_id(raw: *const c_void) -> u64 {
        raw as usize as u64
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.load_object = mock_load_object;
        reflection.load_class = mock_load_class;
        reflection.get_object_id = mock_object_id;
        reflection
    });

    unsafe extern "C" fn sync_path_read(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        kind: u32,
        _: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null() || path.is_null() || mode != sys::VALUE_MODE_TEXT as u32 {
            return false;
        }
        let text: &[u8] = {
            // SAFETY: The host lends a live path and writes only into the provided payload.
            unsafe {
                let path = &*path;
                let field = if path.field.is_null() {
                    ""
                } else {
                    match CStr::from_ptr(path.field).to_str() {
                        Ok(field) => field,
                        Err(_) => return false,
                    }
                };
                match (object_id, field, kind) {
                    (1, "AssetPath.PackageName" | "AssetPath.AssetName", sys::SCRIPT_TYPE_NAME)
                    | (1, "SubPathString", sys::SCRIPT_TYPE_STRING) => b"",
                    (2, "AssetPath.PackageName", sys::SCRIPT_TYPE_NAME) => b"/Game/Hero",
                    (2, "AssetPath.AssetName", sys::SCRIPT_TYPE_NAME) => b"Hero",
                    (2, "SubPathString", sys::SCRIPT_TYPE_STRING) => b"Mesh",
                    _ => return false,
                }
            }
        };
        // SAFETY: The host lends a writable payload whose out_text is backed by capacity bytes.
        unsafe {
            let out = &mut *out;
            if !out.out_text.is_null() {
                if out.capacity <= text.len() as i32 {
                    return false;
                }
                core::ptr::copy_nonoverlapping(
                    text.as_ptr(),
                    out.out_text.cast::<u8>(),
                    text.len(),
                );
            }
            out.text_length = text.len() as i32;
        }
        true
    }

    unsafe extern "C" fn sync_path_write(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        kind: u32,
        _: u32,
        mode: u32,
        payload: *const sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if object_id != 2
            || path.is_null()
            || payload.is_null()
            || mode != sys::VALUE_MODE_TEXT as u32
        {
            return false;
        }
        // SAFETY: The host lends a live path and reads only the provided payload.
        unsafe {
            let path = &*path;
            let field = if path.field.is_null() {
                ""
            } else {
                match CStr::from_ptr(path.field).to_str() {
                    Ok(field) => field,
                    Err(_) => return false,
                }
            };
            match (field, kind) {
                ("AssetPath.PackageName" | "AssetPath.AssetName", sys::SCRIPT_TYPE_NAME) => {
                    !(*payload).text.is_null()
                }
                ("SubPathString", sys::SCRIPT_TYPE_STRING) => !(*payload).text.is_null(),
                _ => false,
            }
        }
    }

    static SYNC_REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = sync_path_read;
        reflection.value_codec_reflection_path_write = sync_path_write;
        reflection
    });

    #[test]
    fn resolve_reports_empty_nul_and_missing_bindings() {
        let empty = FSoftObjectPath::new();
        let error = empty.try_resolve_object().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);
        let context = error.context().expect("context");
        assert_eq!(context.message, "soft object path is empty");
        assert_eq!(context.target.as_deref(), Some("soft object path ''"));
        assert_eq!(context.member.as_deref(), Some("resolve_object"));
        assert!(empty.resolve_object().is_none());

        let error = empty.try_resolve_class().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::InvalidArgument);
        let context = error.context().expect("context");
        assert_eq!(context.message, "soft class path is empty");
        assert_eq!(context.target.as_deref(), Some("soft class path ''"));
        assert_eq!(context.member.as_deref(), Some("resolve_class"));

        let path = FSoftObjectPath::parse("/Game/Hero.Hero").unwrap();
        let error = path.try_resolve_object().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::BindingsUnavailable);
        let context = error.context().expect("context");
        assert_eq!(context.message, "reflection bindings unavailable");
        assert_eq!(context.target.as_deref(), Some("soft object path '/Game/Hero.Hero'"));
        assert_eq!(context.member.as_deref(), Some("resolve_object"));

        let error = path.try_resolve_class().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::BindingsUnavailable);
        let context = error.context().expect("context");
        assert_eq!(context.target.as_deref(), Some("soft class path '/Game/Hero.Hero'"));
        assert_eq!(context.member.as_deref(), Some("resolve_class"));

        let nul_path = FSoftObjectPath::from_asset_path(
            FTopLevelAssetPath::new("/Game/Hero", "Hero"),
            "bad\0sub",
        );
        let error = nul_path.try_resolve_object().unwrap_err();
        assert_eq!(error.code(), ScriptErrorCode::InvalidUtf8);
        assert_eq!(error.context().expect("context").message, "object path contains NUL");
    }

    #[test]
    fn resolve_maps_missing_objects_and_returns_success() {
        let path = FSoftObjectPath::parse("/Game/Hero.Hero").unwrap();
        LOADED_OBJECT.with(|value| value.set(0));
        LOADED_CLASS.with(|value| value.set(0));
        let error = with_reflection(&REFLECTION, || path.try_resolve_object().unwrap_err());
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        let context = error.context().expect("context");
        assert_eq!(context.message, "object path could not be resolved");
        assert_eq!(context.target.as_deref(), Some("soft object path '/Game/Hero.Hero'"));
        assert_eq!(context.member.as_deref(), Some("resolve_object"));
        assert!(with_reflection(&REFLECTION, || path.resolve_object().is_none()));

        let error = with_reflection(&REFLECTION, || path.try_resolve_class().unwrap_err());
        assert_eq!(error.code(), ScriptErrorCode::NotFound);
        let context = error.context().expect("context");
        assert_eq!(context.message, "class path could not be resolved");
        assert_eq!(context.member.as_deref(), Some("resolve_class"));

        LOADED_OBJECT.with(|value| value.set(42));
        LOADED_CLASS.with(|value| value.set(77));
        with_reflection(&REFLECTION, || {
            let object = path.try_resolve_object().expect("object");
            assert_eq!(object.id(), 42);
            assert_eq!(path.resolve_object().map(ObjectPtr::id), Some(42));
            let class = path.try_resolve_class().expect("class");
            assert_eq!(class.id(), 77);
            assert_eq!(path.resolve_class().map(ObjectPtr::id), Some(77));
        });
        LOADED_OBJECT.with(|value| value.set(0));
        LOADED_CLASS.with(|value| value.set(0));
    }

    #[test]
    fn checked_sync_accepts_empty_paths_and_reports_host_failures() {
        with_reflection(&SYNC_REFLECTION, || {
            let mut path = FSoftObjectPath::parse("/Game/Old.Old:Old").unwrap();
            assert!(path.try_sync_from_host(1, "Path"));
            assert_eq!(path, FSoftObjectPath::new());
            assert!(path.try_sync_from_host(2, "Path"));
            assert_eq!(path, FSoftObjectPath::parse("/Game/Hero.Hero:Mesh").unwrap());
            let before = path.clone();
            assert!(!path.try_sync_from_host(3, "Path"));
            assert_eq!(path, before);
            assert!(path.try_sync_to_host(2, "Path"));
            assert!(!path.try_sync_to_host(3, "Path"));
            assert!(FSoftObjectPath::new().try_sync_to_host(2, "Path"));

            let value_path = Path::new("Path");
            assert_eq!(
                FSoftObjectPath::try_read_property(1, &value_path),
                Some(FSoftObjectPath::new())
            );
            assert_eq!(
                FSoftObjectPath::try_read_property(2, &value_path),
                Some(FSoftObjectPath::parse("/Game/Hero.Hero:Mesh").unwrap())
            );
            assert_eq!(FSoftObjectPath::try_read_property(3, &value_path), None);
        });
    }

    #[test]
    fn text_round_trip() {
        let path = FSoftObjectPath::parse("/Game/Hero.Hero:Mesh").unwrap();
        assert_eq!(path.to_string(), "/Game/Hero.Hero:Mesh");
        assert!(path.is_subobject());
        assert!(!path.is_asset());
        assert!(path.is_valid());

        let asset = FSoftObjectPath::parse("/Game/Hero.Hero").unwrap();
        assert!(asset.is_asset());
        assert!(!asset.is_subobject());
        assert_eq!(asset.sub_path(), "");
    }

    #[test]
    fn empty_path_behavior() {
        assert!(FSoftObjectPath::new().is_null());
        assert!(!FSoftObjectPath::new().is_valid());
        assert!(!FSoftObjectPath::new().is_asset());
        assert!(!FSoftObjectPath::new().is_subobject());
        assert_eq!(FSoftObjectPath::new().to_string(), "");
        assert_eq!(FSoftObjectPath::parse("").unwrap(), FSoftObjectPath::new());
        assert!(FSoftObjectPath::parse("NoSeparator").is_none());
    }

    #[test]
    fn asset_path_accessors() {
        let path = FSoftObjectPath::parse("/Game/Hero.Hero:Sub").unwrap();
        assert_eq!(path.asset_path().package_name().as_str(), "/Game/Hero");
        assert_eq!(path.asset_path().asset_name().as_str(), "Hero");
        assert_eq!(path.sub_path(), "Sub");
        assert!(!path.is_asset());
        assert!(path.is_subobject());

        let asset = FSoftObjectPath::parse("/Game/Hero.Hero").unwrap();
        assert!(asset.is_asset());
        assert!(!asset.is_subobject());
    }
}
