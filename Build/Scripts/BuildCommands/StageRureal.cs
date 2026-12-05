using AutomationTool;

namespace Rureal.Automation.BuildCommands;

/// <summary>暂存用于打包目标的 Rureal Rust 动态库与清单。</summary>
[Help("Stages Rureal Rust dynamic libraries and manifests for packaged targets.")]
[Help("Project=<Path>", "The Unreal project root directory.")]
[Help("Release", "Stage the release cargo profile.")]
[Help("Offline", "Pass --offline to cargo.")]
[Help("Versioned", "Stage a versioned dylib and point the manifest at it.")]
[Help("Editor", "Build with RUREAL_WITH_EDITOR=1 for editor-only script code.")]
[Help("Features=<List>", "Forward a comma-separated cargo feature list.")]
[Help("Dependencies=<List>", "Comma-separated Rureal module dependencies.")]
[Help("NotUnloadable", "Mark the module as requiring a process restart to reload.")]
[Help("Unloadable", "Force the module back to unloadable.")]
[Help("Package=<Name>", "Optional script crate to stage; defaults to the project template crate.")]
[Help("Manifest=<Path>", "Optional standalone plugin crate manifest.")]
public class StageRureal : BuildCommand
{
    public override void ExecuteBuild()
    {
        string ProjectRoot = RustStage.NormalizeProjectRoot(ParseRequiredStringParam("Project"));
        string Package = ParseParamValue("Package", string.Empty);
        string Manifest = ParseParamValue("Manifest", string.Empty);
        string Features = ParseParamValue("Features", string.Empty);
        string Dependencies = ParseParamValue("Dependencies", string.Empty);
        bool Release = ParseParam("Release");
        bool Offline = ParseParam("Offline");
        bool Versioned = ParseParam("Versioned");
        bool Editor = ParseParam("Editor");
        bool NotUnloadable = ParseParam("NotUnloadable");
        bool Unloadable = ParseParam("Unloadable");

        RustProcess.Run(
            RustStage.GetPluginRustDirectory(ProjectRoot),
            RustStage.BuildArguments(
                ProjectRoot,
                Package,
                Manifest,
                Release,
                Offline,
                Versioned,
                Editor,
                Features,
                Dependencies,
                NotUnloadable,
                Unloadable));
    }
}
