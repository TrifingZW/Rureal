//! `stage` 命令的命令行选项。

use std::path::PathBuf;

pub const DEFAULT_PACKAGE: &str = "rureal_template";

#[derive(Clone, Debug)]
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
    /// UE 架构（x64/arm64）或清单中的规范架构（x86_64/arm64）。
    pub architecture: Option<String>,
    pub target_triple: Option<String>,
    /// UBT 生成的 PostBuild 脚本同目录下的 TargetMetadata.json，不按时间猜收据。
    pub ubt_metadata: Option<PathBuf>,
    pub project_root: Option<PathBuf>,
    pub manifest: Option<PathBuf>,
    pub dependencies: Vec<String>,
    pub unloadable_override: Option<bool>,
    pub load_order: bool,
    /// 仅从该 UE 目标的现有清单导出顺序，不启动脚本 crate 构建。
    pub load_order_only: bool,
    pub load_order_output: Option<PathBuf>,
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
            || self.target_configuration.as_deref().is_some_and(|value| {
                value.eq_ignore_ascii_case("Shipping") || value.eq_ignore_ascii_case("Test")
            })
    }

    pub fn parse(arguments: Vec<String>) -> Result<Self, String> {
        let mut options = Self {
            package: std::env::var("RUREAL_STAGE_PACKAGE")
                .ok()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| DEFAULT_PACKAGE.to_string()),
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
            architecture: None,
            target_triple: None,
            ubt_metadata: None,
            project_root: None,
            manifest: None,
            dependencies: Vec::new(),
            unloadable_override: None,
            load_order: false,
            load_order_only: false,
            load_order_output: None,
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
                "--architecture" | "--arch" => {
                    options.architecture =
                        Some(take_value(&arguments, &mut index, "--architecture")?);
                }
                "--ubt-metadata" => {
                    options.ubt_metadata =
                        Some(PathBuf::from(take_value(&arguments, &mut index, "--ubt-metadata")?));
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
                "--load-order-only" => options.load_order_only = true,
                "--load-order-output" => {
                    options.load_order_output = Some(PathBuf::from(take_value(
                        &arguments,
                        &mut index,
                        "--load-order-output",
                    )?));
                }
                other => return Err(format!("unknown stage argument '{other}'")),
            }
            index += 1;
        }

        if options.load_order_output.is_some() && !options.load_order_only && !options.load_order {
            return Err("--load-order-output requires --load-order or --load-order-only".into());
        }
        Ok(options)
    }
}

fn take_value(arguments: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    let value = arguments
        .get(*index + 1)
        .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
        .ok_or_else(|| format!("{flag} requires a value"))?;
    *index += 1;
    Ok(value.clone())
}
