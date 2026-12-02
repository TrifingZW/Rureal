using System.IO;
using AutomationTool;

namespace Rureal.Automation.BuildCommands;

/// <summary>通过 cargo xtask 创建 Rureal 项目、模块或插件模板。</summary>
[Help("Creates a Rureal game project, project module or plugin template through cargo xtask.")]
[Help("Project=<Path>", "The Unreal project root directory.")]
[Help("Module=<Name>", "snake_case project module to create.")]
[Help("Plugin=<Name>", "snake_case plugin to create under Plugins/.")]
[Help("Game=<Name>", "New game project name to create.")]
[Help("Destination=<Path>", "Parent directory for -Game; defaults to the current directory.")]
public class GenerateRustProject : BuildCommand
{
    public override void ExecuteBuild()
    {
        string Module = ParseParamValue("Module", string.Empty);
        string Plugin = ParseParamValue("Plugin", string.Empty);
        string Game = ParseParamValue("Game", string.Empty);
        string ProjectRoot = RustStage.NormalizeProjectRoot(ParseRequiredStringParam("Project"));

        if (string.IsNullOrWhiteSpace(Game))
        {
            if (string.IsNullOrWhiteSpace(Module) == string.IsNullOrWhiteSpace(Plugin))
            {
                throw new AutomationException("Provide exactly one of -Module=<name>, -Plugin=<name> or -Game=<name>.");
            }

            string Arguments = "xtask new --project \"" + ProjectRoot + "\"";
            Arguments += string.IsNullOrWhiteSpace(Module)
                ? " --plugin \"" + Plugin + "\""
                : " --module \"" + Module + "\"";

            RustProcess.Run(RustStage.GetPluginRustDirectory(ProjectRoot), Arguments);
            return;
        }

        if (!string.IsNullOrWhiteSpace(Module) || !string.IsNullOrWhiteSpace(Plugin))
        {
            throw new AutomationException("Do not combine -Game with -Module or -Plugin.");
        }

        string Destination = ParseParamValue("Destination", Directory.GetCurrentDirectory());
        string GameArguments = "xtask new --game \"" + Game + "\" --destination \"" + Destination + "\"";
        RustProcess.Run(RustStage.GetPluginRustDirectory(ProjectRoot), GameArguments);
    }
}
