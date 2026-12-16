using AutomationTool;

namespace Rureal.Automation.BuildCommands;

/// <summary>
/// 兼容入口：与 <see cref="StageRureal"/> 使用同一套参数和实现。
/// </summary>
[Help("Builds and stages the project's Rureal Rust modules using cargo xtask.")]
[Help("Project=<Path>", "The Unreal project root directory.")]
[Help("Target=<Name>", "UE target name.")]
[Help("TargetType=<Type>", "Editor, Game, Client or Server.")]
[Help("Configuration=<Config>", "UE configuration.")]
[Help("Platform=<Name>", "UE target platform.")]
[Help("Architecture=<Name>", "Single UE architecture: x64 or arm64.")]
[Help("TargetTriple=<Triple>", "Exact Rust target triple.")]
[Help("Release", "Build with the release cargo profile.")]
[Help("Offline", "Pass --offline to cargo.")]
[Help("Versioned", "Stage a versioned dylib and point the manifest at it.")]
[Help("Editor", "Build with RUREAL_WITH_EDITOR=1 for editor-only script code.")]
[Help("Features=<List>", "Forward a comma-separated cargo feature list.")]
[Help("Dependencies=<List>", "Comma-separated Rureal module dependencies.")]
[Help("NotUnloadable", "Mark the module as requiring a process restart to reload.")]
[Help("Unloadable", "Force the module back to unloadable.")]
[Help("Package=<Name>", "Legacy single-package selection from the project workspace.")]
[Help("Module=<Name>", "Optional discovered module names; comma-separated; defaults to all modules.")]
[Help("All", "Build every discovered project module (default when no selector is supplied).")]
[Help("Manifest=<Path>", "Optional standalone plugin crate manifest.")]
public class BuildRust : StageRureal
{
}
