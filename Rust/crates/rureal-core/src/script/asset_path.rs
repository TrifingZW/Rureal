//! `FTopLevelAssetPath` 的反射包装。
//!
//! 引擎以包名与资产名两个 `FName` 表示顶层资产路径；本类型按字段名称同步，
//! 不依赖引擎结构体的 Rust 内存布局。

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::name::FName;
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FTopLevelAssetPath`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FTopLevelAssetPath {
    package_name: FName,
    asset_name: FName,
}

impl FTopLevelAssetPath {
    /// 由包名与资产名创建路径。
    pub fn new(package_name: impl Into<String>, asset_name: impl Into<String>) -> Self {
        Self {
            package_name: FName::new(package_name),
            asset_name: FName::new(asset_name),
        }
    }

    /// 由已解析的引擎名称创建路径。
    pub fn from_names(package_name: FName, asset_name: FName) -> Self {
        Self {
            package_name,
            asset_name,
        }
    }

    /// 包名。
    pub fn package_name(&self) -> &FName {
        &self.package_name
    }

    /// 资产名。
    pub fn asset_name(&self) -> &FName {
        &self.asset_name
    }

    /// 包名与资产名是否均非空。
    pub fn is_valid(&self) -> bool {
        !self.package_name.is_none() && !self.asset_name.is_none()
    }

    /// 是否为空路径。
    pub fn is_empty(&self) -> bool {
        !self.is_valid()
    }

    /// 解析 `Package.Asset` 文本；以最后一个点号分隔，缺少任一部分时返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        let (package_name, asset_name) = value.rsplit_once('.')?;
        if package_name.is_empty() || asset_name.is_empty() {
            return None;
        }

        Some(Self::new(package_name, asset_name))
    }
}

impl core::fmt::Display for FTopLevelAssetPath {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "{}.{}", self.package_name, self.asset_name)
    }
}

impl core::fmt::Debug for FTopLevelAssetPath {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_tuple("FTopLevelAssetPath")
            .field(&self.package_name)
            .field(&self.asset_name)
            .finish()
    }
}

impl StructSync for FTopLevelAssetPath {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.package_name = FName::read_property(object_id, &path.with_field("PackageName"));
        self.asset_name = FName::read_property(object_id, &path.with_field("AssetName"));
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.package_name.write_property(object_id, &path.with_field("PackageName"));
        self.asset_name.write_property(object_id, &path.with_field("AssetName"));
    }
}

impl RurealValue for FTopLevelAssetPath {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_names(
            FName::read_property(object_id, &path.with_field("PackageName")),
            FName::read_property(object_id, &path.with_field("AssetName")),
        )
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.package_name.write_property(object_id, &path.with_field("PackageName"));
        self.asset_name.write_property(object_id, &path.with_field("AssetName"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("PackageName", |encoder| encoder.value(&self.package_name))
                && encoder.field("AssetName", |encoder| encoder.value(&self.asset_name))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessors_and_validity() {
        let path = FTopLevelAssetPath::new("/Game/Characters/Hero", "Hero");
        assert_eq!(path.package_name().as_str(), "/Game/Characters/Hero");
        assert_eq!(path.asset_name().as_str(), "Hero");
        assert!(path.is_valid());
        assert!(!path.is_empty());

        assert!(!FTopLevelAssetPath::default().is_valid());
        assert!(FTopLevelAssetPath::default().is_empty());
        assert!(!FTopLevelAssetPath::new("", "Hero").is_valid());
        assert!(!FTopLevelAssetPath::new("/Game/Hero", "").is_valid());
    }

    #[test]
    fn display_and_parse_round_trip() {
        let path = FTopLevelAssetPath::new("/Game/Characters/Hero", "Hero");
        assert_eq!(path.to_string(), "/Game/Characters/Hero.Hero");
        assert_eq!(FTopLevelAssetPath::parse("/Game/Characters/Hero.Hero"), Some(path));
    }

    #[test]
    fn parse_uses_the_last_separator() {
        let path = FTopLevelAssetPath::parse("/Game/Generated.Objects.Hero").unwrap();
        assert_eq!(path.package_name().as_str(), "/Game/Generated.Objects");
        assert_eq!(path.asset_name().as_str(), "Hero");
    }

    #[test]
    fn invalid_text_is_rejected() {
        assert_eq!(FTopLevelAssetPath::parse("NoSeparator"), None);
        assert_eq!(FTopLevelAssetPath::parse(".Hero"), None);
        assert_eq!(FTopLevelAssetPath::parse("/Game/Hero."), None);
    }
}
