//! `stage` 命令的命令行选项。

use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct StageOptions {
    /// 显式选择的旧式包名；仅在未使用模块选择时生效。
    pub package: Option<String>,
    /// 选择的项目模块名；可重复。
    pub modules: Vec<String>,
    /// 显式选择全部项目模块。
    pub all: bool,
    pub release: bool,
    pub offline: bool,
    pub versioned: bool,
    /// 临时 Editor 夹具仍绑定 UBT 收据，但不发布运行时依赖。
    pub temporary_fixture: bool,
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
    /// 显式指定的目标绑定工作区根；P6 起工作区是唯一受支持的生成链。
    pub bindings_workspace: Option<PathBuf>,
    /// 宿主当前指纹；用于部署前拒绝过期的宿主/脚本组合。
    pub expected_abi_fingerprint: Option<String>,
    /// 只校验目标、语料与工作区准备状态，不构建或投放。
    pub preflight: bool,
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
            package: None,
            modules: Vec::new(),
            all: false,
            release: false,
            offline: false,
            versioned: false,
            temporary_fixture: false,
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
            bindings_workspace: None,
            expected_abi_fingerprint: None,
            preflight: false,
        };

        let mut index = 0;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--package" => {
                    options.package = Some(take_value(&arguments, &mut index, "--package")?);
                }
                "--module" => {
                    options.modules.push(take_value(&arguments, &mut index, "--module")?);
                }
                "--all" => options.all = true,
                "--release" => options.release = true,
                "--offline" => options.offline = true,
                "--versioned" => options.versioned = true,
                "--temporary-fixture" => options.temporary_fixture = true,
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
                "--bindings-workspace" => {
                    options.bindings_workspace = Some(PathBuf::from(take_value(
                        &arguments,
                        &mut index,
                        "--bindings-workspace",
                    )?));
                }
                "--expected-abi-fingerprint" => {
                    options.expected_abi_fingerprint =
                        Some(take_value(&arguments, &mut index, "--expected-abi-fingerprint")?);
                }
                "--preflight" => options.preflight = true,
                other => return Err(format!("unknown stage argument '{other}'")),
            }
            index += 1;
        }

        if options.package.is_none()
            && options.modules.is_empty()
            && !options.all
            && options.manifest.is_none()
        {
            options.package =
                std::env::var("RUREAL_STAGE_PACKAGE").ok().filter(|name| !name.is_empty());
        }
        if options.manifest.is_some()
            && (options.package.is_some() || !options.modules.is_empty() || options.all)
        {
            return Err("--manifest cannot be combined with --package, --module or --all".into());
        }
        if options.package.is_some() && (!options.modules.is_empty() || options.all) {
            return Err("--package cannot be combined with --module or --all".into());
        }
        if options.all && !options.modules.is_empty() {
            return Err("--all cannot be combined with --module".into());
        }
        if options.load_order_output.is_some() && !options.load_order_only && !options.load_order {
            return Err("--load-order-output requires --load-order or --load-order-only".into());
        }
        options.validate_temporary_fixture()?;
        Ok(options)
    }

    pub(crate) fn validate_temporary_fixture(&self) -> Result<(), String> {
        if !self.temporary_fixture {
            return Ok(());
        }
        if self.manifest.is_none()
            || self.package.is_some()
            || !self.modules.is_empty()
            || self.all
            || self.load_order
            || self.load_order_only
            || self.load_order_output.is_some()
            || self.preflight
        {
            return Err("--temporary-fixture requires a single --manifest without project selectors or load-order options".into());
        }
        if self.project_root.is_none()
            || self.target_name.is_none()
            || !self.target_type.as_deref().is_some_and(|kind| kind.eq_ignore_ascii_case("Editor"))
            || self.ubt_metadata.is_none()
            || !self.versioned
        {
            return Err("--temporary-fixture requires --project, --target, --target-type Editor, --ubt-metadata and --versioned".into());
        }
        Ok(())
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
