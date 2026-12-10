//! `stage` 命令的命令行选项。

use std::path::PathBuf;

pub const DEFAULT_PACKAGE: &str = "rureal_template";

pub struct StageOptions {
    pub package: String,
    pub release: bool,
    pub offline: bool,
    pub versioned: bool,
    pub editor: bool,
    pub features: Option<String>,
    pub target_name: Option<String>,
    pub target_type: Option<String>,
    pub target_configuration: Option<String>,
    pub ue_build_id: Option<String>,
    pub schema_hash: Option<String>,
    pub platform: Option<String>,
    pub target_triple: Option<String>,
    pub project_root: Option<PathBuf>,
    pub manifest: Option<PathBuf>,
    pub dependencies: Vec<String>,
    pub unloadable_override: Option<bool>,
    pub load_order: bool,
}

impl StageOptions {
    /// UBT `Editor` 目标与显式 `--editor` 都启用编辑器脚本分支。
    pub fn editor(&self) -> bool {
        self.editor
            || self.target_type.as_deref().is_some_and(|value| value.eq_ignore_ascii_case("Editor"))
    }

    /// `Shipping`/`Test` 使用 release profile。
    pub fn release(&self) -> bool {
        self.release
            || self
                .target_configuration
                .as_deref()
                .is_some_and(|value| matches!(value, "Shipping" | "Test"))
    }

    pub fn parse(arguments: Vec<String>) -> Result<Self, String> {
        let mut options = Self {
            package: DEFAULT_PACKAGE.to_string(),
            release: false,
            offline: false,
            versioned: false,
            editor: false,
            features: None,
            target_name: None,
            target_type: None,
            target_configuration: None,
            ue_build_id: None,
            schema_hash: None,
            platform: None,
            target_triple: None,
            project_root: None,
            manifest: None,
            dependencies: Vec::new(),
            unloadable_override: None,
            load_order: false,
        };

        let mut index = 0;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--package" => {
                    options.package = take_value(&arguments, &mut index, "--package")?;
                }
                "--release" => options.release = true,
                "--offline" => options.offline = true,
                "--versioned" => options.versioned = true,
                "--editor" => options.editor = true,
                "--features" => {
                    options.features = Some(take_value(&arguments, &mut index, "--features")?);
                }
                "--target" => {
                    options.target_name = Some(take_value(&arguments, &mut index, "--target")?);
                }
                "--target-type" => {
                    options.target_type =
                        Some(take_value(&arguments, &mut index, "--target-type")?);
                }
                "--configuration" => {
                    options.target_configuration =
                        Some(take_value(&arguments, &mut index, "--configuration")?);
                }
                "--ue-build-id" => {
                    options.ue_build_id =
                        Some(take_value(&arguments, &mut index, "--ue-build-id")?);
                }
                "--schema-hash" => {
                    options.schema_hash =
                        Some(take_value(&arguments, &mut index, "--schema-hash")?);
                }
                "--platform" => {
                    options.platform = Some(take_value(&arguments, &mut index, "--platform")?);
                }
                "--target-triple" => {
                    options.target_triple =
                        Some(take_value(&arguments, &mut index, "--target-triple")?);
                }
                "--project" => {
                    options.project_root =
                        Some(PathBuf::from(take_value(&arguments, &mut index, "--project")?));
                }
                "--manifest" => {
                    options.manifest =
                        Some(PathBuf::from(take_value(&arguments, &mut index, "--manifest")?));
                }
                "--dependency" => {
                    options.dependencies.push(take_value(&arguments, &mut index, "--dependency")?);
                }
                "--not-unloadable" => options.unloadable_override = Some(false),
                "--unloadable" => options.unloadable_override = Some(true),
                "--load-order" => options.load_order = true,
                other => return Err(format!("unknown stage argument '{other}'")),
            }
            index += 1;
        }

        Ok(options)
    }
}

fn take_value(arguments: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    let value = arguments.get(*index + 1).ok_or_else(|| format!("{flag} requires a value"))?;
    *index += 1;
    Ok(value.clone())
}
