using AutomationTool;

namespace Rureal.Automation.BuildCommands;

/// <summary>通过 cargo xtask 创建 Rureal 项目模块或插件模板。</summary>
[Help("Creates a Rureal project module or plugin template through cargo xtask.")]
[Help("Project=<Path>", "The Unreal project root directory.")]
[Help("Module=<Name>", "kebab-case project module to create (for example my-module).")]
[Help("Plugin=<Name>", "kebab-case plugin name to create under Plugins/ (for example my-plugin).")]
public class GenerateRustProject : BuildCommand
{
    public override void ExecuteBuild()
    {
        string Module = ParseParamValue("Module", string.Empty);
        string Plugin = ParseParamValue("Plugin", string.Empty);
        string ProjectRoot = RustStage.NormalizeProjectRoot(ParseRequiredStringParam("Project"));

        if (string.IsNullOrWhiteSpace(Module) == string.IsNullOrWhiteSpace(Plugin))
        {
            throw new AutomationException("Provide exactly one of -Module=<name> or -Plugin=<name>.");
        }

        bool IsPlugin = string.IsNullOrWhiteSpace(Module);
        RustProcess.Run(RustStage.GetPluginRustDirectory(ProjectRoot),
            ["xtask", "new", "--project", ProjectRoot, IsPlugin ? "--plugin" : "--module", IsPlugin ? Plugin : Module]);
    }
}
