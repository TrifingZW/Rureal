using System;
using System.Collections.Generic;
using System.IO;
using AutomationTool;

namespace Rureal.Automation.BuildCommands;

/// <summary>与 UBT、手动投放、热重载共用 xtask 的构建身份和收据处理。</summary>
[Help("Stages Rureal Rust dynamic libraries and manifests for a single UE target.")]
[Help("Project=<Path>", "Project directory or .uproject.")]
[Help("Target=<Name>", "UE target name; defaults to the conventional project name and type suffix.")]
[Help("TargetType=<Type>", "Editor, Game (default), Client or Server.")]
[Help("Configuration=<Config>", "UE configuration; Shipping/Test select release.")]
[Help("Platform=<Name>", "UE target platform: Win64, Mac, Linux or LinuxArm64.")]
[Help("Architecture=<Name>", "Single UE target architecture: x64 or arm64.")]
[Help("TargetTriple=<Triple>", "Exact Rust target triple, checked against the UE target.")]
[Help("Release", "Select Shipping if no configuration is supplied.")]
[Help("Offline", "Pass --offline to cargo.")]
[Help("Versioned", "Content-addressed staging is always enabled by UAT.")]
[Help("Editor", "Shorthand for -TargetType=Editor.")]
[Help("Features=<List>", "Forward a comma-separated cargo feature list.")]
[Help("Dependencies=<List>", "Comma-separated Rureal module dependencies.")]
[Help("NotUnloadable", "Mark the module as requiring a process restart to reload.")]
[Help("Unloadable", "Force the module back to unloadable.")]
[Help("Package=<Name>", "Legacy single-package selection from the project workspace.")]
[Help("Module=<Name>", "Optional discovered module names; comma-separated; defaults to all modules.")]
[Help("All", "Stage every discovered project module (default when no selector is supplied).")]
[Help("Manifest=<Path>", "Optional standalone plugin crate manifest.")]
[Help("LoadOrder", "Emit the matching load order after staging.")]
[Help("BindingsWorkspace=<Path>", "Generated bindings workspace to validate; the plugin PostBuild default is Intermediate/Rureal/Bindings.")]
[Help("ExpectedAbiFingerprint=<Fingerprint>", "Refuse staging when the reflection target/fingerprint does not match the running host.")]
[Help("Preflight", "Validate target identity, reflection corpus and workspace without building or deploying.")]
public class StageRureal : BuildCommand
{
    protected virtual bool LoadOrderOnly => false;

    public override void ExecuteBuild()
    {
        string Project = RustStage.NormalizeProjectRoot(ParseRequiredStringParam("Project"));
        List<string> Arguments = ["xtask", "stage", "--project", Project];
        void Option(string Name, string Flag, bool IsPath = false)
        {
            string Value = ParseParamValue(Name, string.Empty);
            if (!string.IsNullOrWhiteSpace(Value))
            {
                Arguments.Add(Flag);
                Arguments.Add(IsPath ? Path.GetFullPath(Value) : Value);
            }
        }

        Option("Target", "--target");
        Option("TargetType", "--target-type");
        Option("Configuration", "--configuration");
        Option("Platform", "--platform");
        Option("Architecture", "--architecture");
        Option("TargetTriple", "--target-triple");
        if (ParseParam("Editor")) Arguments.Add("--editor");
        if (ParseParam("Release")) Arguments.Add("--release");
        if (LoadOrderOnly)
        {
            Arguments.Add("--load-order-only");
            Option("Output", "--load-order-output", true);
        }
        else
        {
            Arguments.Add("--versioned");
            if (ParseParam("All")) Arguments.Add("--all");
            Option("Package", "--package");
            Option("Manifest", "--manifest", true);
            foreach (string Module in ParseParamValue("Module", string.Empty).Split(
                         ',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
            {
                Arguments.Add("--module");
                Arguments.Add(Module);
            }
            Option("Features", "--features");
            Option("UeBuildId", "--ue-build-id");
            Option("SchemaHash", "--schema-hash");
            if (ParseParam("Offline")) Arguments.Add("--offline");
            Option("BindingsWorkspace", "--bindings-workspace", true);
            Option("ExpectedAbiFingerprint", "--expected-abi-fingerprint");
            if (ParseParam("Preflight")) Arguments.Add("--preflight");
            if (ParseParam("LoadOrder")) Arguments.Add("--load-order");
            if (ParseParam("NotUnloadable") && ParseParam("Unloadable"))
            {
                throw new AutomationException("Do not combine -NotUnloadable with -Unloadable.");
            }
            if (ParseParam("NotUnloadable")) Arguments.Add("--not-unloadable");
            if (ParseParam("Unloadable")) Arguments.Add("--unloadable");
            foreach (string Dependency in ParseParamValue("Dependencies", string.Empty).Split(
                         ',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
            {
                Arguments.Add("--dependency");
                Arguments.Add(Dependency);
            }
        }
        RustProcess.Run(RustStage.GetPluginRustDirectory(Project), Arguments);
    }
}
