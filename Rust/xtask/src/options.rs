//! `stage` 命令的命令行选项。

use std::path::PathBuf;

pub(crate) const DEFAULT_PACKAGE: &str = "rureal_template";

pub(crate) struct StageOptions {
    pub(crate) package: String,
    pub(crate) release: bool,
    pub(crate) offline: bool,
    pub(crate) versioned: bool,
    pub(crate) editor: bool,
    pub(crate) features: Option<String>,
    pub(crate) target_type: Option<String>,
    pub(crate) target_configuration: Option<String>,
    pub(crate) project_root: Option<PathBuf>,
    pub(crate) manifest: Option<PathBuf>,
    pub(crate) dependencies: Vec<String>,
    pub(crate) unloadable_override: Option<bool>,
}

impl StageOptions {
    /// UBT `Editor` 目标与显式 `--editor` 都启用编辑器脚本分支。
    pub(crate) fn editor(&self) -> bool {
        self.editor
            || self.target_type.as_deref().is_some_and(|value| value.eq_ignore_ascii_case("Editor"))
    }

    /// `Shipping`/`Test` 使用 release profile。
    pub(crate) fn release(&self) -> bool {
        self.release
            || self
                .target_configuration
                .as_deref()
                .is_some_and(|value| matches!(value, "Shipping" | "Test"))
    }

    pub(crate) fn parse(arguments: Vec<String>) -> Self {
        let mut options = Self {
            package: DEFAULT_PACKAGE.to_string(),
            release: false,
            offline: false,
            versioned: false,
            editor: false,
            features: None,
            target_type: None,
            target_configuration: None,
            project_root: None,
            manifest: None,
            dependencies: Vec::new(),
            unloadable_override: None,
        };

        let mut index = 0;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--package" => {
                    if let Some(value) = arguments.get(index + 1) {
                        options.package = value.clone();
                        index += 1;
                    }
                }
                "--release" => options.release = true,
                "--offline" => options.offline = true,
                "--versioned" => options.versioned = true,
                "--editor" => options.editor = true,
                "--features" => {
                    if let Some(value) = arguments.get(index + 1) {
                        options.features = Some(value.clone());
                        index += 1;
                    }
                }
                "--target-type" => {
                    if let Some(value) = arguments.get(index + 1) {
                        options.target_type = Some(value.clone());
                        index += 1;
                    }
                }
                "--configuration" => {
                    if let Some(value) = arguments.get(index + 1) {
                        options.target_configuration = Some(value.clone());
                        index += 1;
                    }
                }
                "--project" => {
                    if let Some(value) = arguments.get(index + 1) {
                        options.project_root = Some(PathBuf::from(value));
                        index += 1;
                    }
                }
                "--manifest" => {
                    if let Some(value) = arguments.get(index + 1) {
                        options.manifest = Some(PathBuf::from(value));
                        index += 1;
                    }
                }
                "--dependency" => {
                    if let Some(value) = arguments.get(index + 1) {
                        options.dependencies.push(value.clone());
                        index += 1;
                    }
                }
                "--not-unloadable" => options.unloadable_override = Some(false),
                "--unloadable" => options.unloadable_override = Some(true),
                other => eprintln!("warning: ignoring unknown argument '{other}'"),
            }
            index += 1;
        }

        options
    }
}
