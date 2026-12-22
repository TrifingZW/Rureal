//! 供脚本属性与函数参数使用的反射 `FText` 值。
//!
//! 显示字符串单独保存，命名空间、键与源字符串组成可往返的身份。
//! 跨宿主 ABI 传输时，所有文本使用按 UTF-8 字节计长的 RFT2 帧。

use std::ffi::CString;
use std::fmt;
use std::fmt::Write as _;

use rureal_sys as sys;

use crate::script::access;
use crate::script::value::{
    OwnedScriptValue, Path, PropertyValueEncoder, RurealValue, SIDE_VALUE, ToOwnedScriptValue,
};

const WIRE_PREFIX: &str = "\u{1f}RFT2\u{1f}";
const LENGTH_WIDTH: usize = 8;
const MAX_WIRE_BYTES: usize = i32::MAX as usize - 1;

/// 反射的 Unreal `FText` 值。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FText {
    display: String,
    namespace: String,
    key: String,
    source: String,
}

impl FText {
    /// 从任意字符串类值创建不可本地化的文本。
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        Self {
            display: value.clone(),
            namespace: String::new(),
            key: String::new(),
            source: value,
        }
    }

    /// 创建保留命名空间、键与源字符串的本地化文本。
    pub fn localizable(
        namespace: impl Into<String>,
        key: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        let source = source.into();
        Self {
            display: source.clone(),
            namespace: namespace.into(),
            key: key.into(),
            source,
        }
    }

    /// 从宿主或容器载荷恢复文本；无效载荷按现有读取接口的默认值处理。
    pub fn from_wire(value: &str) -> Self {
        Self::try_from_wire(value).unwrap_or_default()
    }

    /// 校验并解码完整 RFT2 帧；不接受无帧文本或旧协议。
    pub fn try_from_wire(value: &str) -> Option<Self> {
        if value.len() > MAX_WIRE_BYTES || value.as_bytes().contains(&0) {
            return None;
        }
        let mut rest = value.strip_prefix(WIRE_PREFIX)?;
        let namespace = take_field(&mut rest)?;
        let key = take_field(&mut rest)?;
        let source = take_field(&mut rest)?;
        let display = take_field(&mut rest)?;
        if !rest.is_empty() {
            return None;
        }
        Some(Self {
            namespace: namespace.into(),
            key: key.into(),
            source: source.into(),
            display: display.into(),
        })
    }

    /// 构造供宿主或容器使用的帧；不可传输的值返回空字符串（不是有效帧）。
    pub fn to_wire(&self) -> String {
        self.try_to_wire().unwrap_or_default()
    }

    /// 构造 RFT2 帧；拒绝含 NUL 或超出 ABI 容量的值。
    pub fn try_to_wire(&self) -> Option<String> {
        let fields = [&self.namespace, &self.key, &self.source, &self.display];
        let len = fields
            .iter()
            .try_fold(WIRE_PREFIX.len() + LENGTH_WIDTH * fields.len(), |len, field| {
                len.checked_add(field.len())
            })?;
        if len > MAX_WIRE_BYTES || fields.iter().any(|field| field.as_bytes().contains(&0)) {
            return None;
        }
        let mut wire = String::with_capacity(len);
        wire.push_str(WIRE_PREFIX);
        for field in fields {
            write!(wire, "{:0LENGTH_WIDTH$x}", field.len()).expect("writing to String");
            wire.push_str(field);
        }
        Some(wire)
    }

    /// 以 UTF-8 借用显示文本。
    pub fn as_str(&self) -> &str {
        &self.display
    }

    /// 本地化命名空间；不可本地化文本为空。
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// 本地化键；不可本地化文本为空。
    pub fn key(&self) -> &str {
        &self.key
    }

    /// 源字符串；不可本地化文本与显示文本相同。
    pub fn source(&self) -> &str {
        &self.source
    }

    /// 返回拥有的显示字符串。
    pub fn into_string(self) -> String {
        self.display
    }

    /// 显示文本是否为空。
    pub fn is_empty(&self) -> bool {
        self.display.is_empty()
    }
}

fn take_field<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let (header, body) = rest.split_at_checked(LENGTH_WIDTH)?;
    let mut len = 0u32;
    for digit in header.bytes() {
        len = (len << 4)
            | u32::from(match digit {
                b'0'..=b'9' => digit - b'0',
                b'a'..=b'f' => digit - b'a' + 10,
                _ => return None,
            });
    }
    // Check both the byte bound and the UTF-8 boundary before allocating.
    let (field, tail) = body.split_at_checked(len as usize)?;
    *rest = tail;
    Some(field)
}

impl From<&str> for FText {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for FText {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<FText> for String {
    fn from(value: FText) -> Self {
        value.display
    }
}

impl fmt::Display for FText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.display)
    }
}

impl AsRef<str> for FText {
    fn as_ref(&self) -> &str {
        &self.display
    }
}

impl core::ops::Deref for FText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.display
    }
}

impl fmt::Debug for FText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FText")
            .field("display", &self.display)
            .field("namespace", &self.namespace)
            .field("key", &self.key)
            .field("source", &self.source)
            .finish()
    }
}

impl RurealValue for FText {
    const KIND: u32 = sys::SCRIPT_TYPE_TEXT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_wire(
            &access::try_get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE)
                .unwrap_or_default(),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        let wire = access::try_get_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE)?;
        Self::try_from_wire(&wire)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        if let Some(wire) = self.try_to_wire() {
            let _ =
                access::try_set_element_string(object_id, path, 0, Self::KIND, SIDE_VALUE, &wire);
        }
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.leaf(self.to_owned_script_value())
    }
}

impl ToOwnedScriptValue for FText {
    fn to_owned_script_value(&self) -> OwnedScriptValue {
        OwnedScriptValue::text(
            sys::SCRIPT_TYPE_TEXT,
            self.try_to_wire().and_then(|wire| CString::new(wire).ok()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};

    static EMPTY_WIRE: LazyLock<String> = LazyLock::new(|| FText::default().to_wire());
    static VALUE_WIRE: LazyLock<String> =
        LazyLock::new(|| FText::localizable("N", "K", "S").to_wire());

    unsafe extern "C" fn path_read(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        kind: u32,
        _: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null()
            || path.is_null()
            || kind != sys::SCRIPT_TYPE_TEXT
            || mode != sys::VALUE_MODE_TEXT as u32
        {
            return false;
        }
        let text: &[u8] = match object_id {
            1 => EMPTY_WIRE.as_bytes(),
            2 => VALUE_WIRE.as_bytes(),
            4 => b"not-a-frame",
            _ => return false,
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

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = path_read;
        reflection
    });

    #[test]
    fn try_read_property_distinguishes_frames_and_host_failures() {
        with_reflection(&REFLECTION, || {
            let path = Path::new("Text");
            assert_eq!(FText::try_read_property(1, &path), Some(FText::default()));
            assert_eq!(FText::try_read_property(2, &path), Some(FText::localizable("N", "K", "S")));
            assert_eq!(FText::try_read_property(3, &path), None);
            assert_eq!(FText::try_read_property(4, &path), None);
            assert_eq!(FText::read_property(3, &path), FText::default());
        });
    }

    #[test]
    fn plain_text_always_has_a_frame() {
        for display in ["", "Hello", "\u{1f}RFT1\u{1f}N\u{1f}K\u{1f}S\u{1f}D"] {
            let text = FText::new(display);
            let wire = text.to_wire();
            assert!(wire.starts_with(WIRE_PREFIX));
            assert_eq!(FText::try_from_wire(&wire), Some(text));
        }
        let inner = FText::localizable("N", "K", "S").to_wire();
        assert_eq!(FText::new("a\0b").try_to_wire(), None);
        let plain = FText::new(inner.as_str());
        assert_ne!(plain.to_wire(), inner);
        assert_eq!(FText::try_from_wire(&plain.to_wire()), Some(plain));
    }

    #[test]
    fn adjacent_empty_fields_and_boundary_separators_are_distinct() {
        let left = FText::localizable("N\u{1f}", "", "S");
        let right = FText::localizable("N", "\u{1f}", "S");
        assert_ne!(left.to_wire(), right.to_wire());
        for text in [left, right, FText::localizable("N", "", "")] {
            assert_eq!(FText::try_from_wire(&text.to_wire()), Some(text));
        }
    }

    #[test]
    fn wire_lengths_are_utf8_bytes_and_source_is_independent_of_display() {
        let wire = "\u{1f}RFT2\u{1f}00000003\u{754c}0000000000000004\u{1f680}00000003a\u{e9}";
        let text = FText::try_from_wire(wire).unwrap();
        assert_eq!(text.namespace(), "\u{754c}");
        assert_eq!(text.key(), "");
        assert_eq!(text.source(), "\u{1f680}");
        assert_eq!(text.as_str(), "a\u{e9}");
        assert_eq!(text.to_wire(), wire);
    }

    #[test]
    fn malformed_frames_never_produce_localization_identity() {
        let wire = FText::localizable("N", "K", "S").to_wire();
        for end in 0..wire.len() {
            assert_eq!(FText::try_from_wire(&wire[..end]), None);
        }
        for bad in [
            format!("{wire}extra"),
            format!("{WIRE_PREFIX}ffffffff"),
            format!("{WIRE_PREFIX}+0000000"),
            format!("{WIRE_PREFIX}0000000A0123456789000000000000000000000000"),
            format!("{WIRE_PREFIX}00000001\u{e9}000000000000000000000000"),
            format!("{WIRE_PREFIX}00000000{}", "0000000000000003a\0b00000000"),
            "\u{1f}RFT1\u{1f}N\u{1f}K\u{1f}S\u{1f}D".into(),
        ] {
            assert_eq!(FText::try_from_wire(&bad), None, "{bad:?}");
            assert_eq!(FText::from_wire(&bad), FText::default());
        }
    }
}
