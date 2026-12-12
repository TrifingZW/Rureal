using AutomationTool;

namespace Rureal.Automation.BuildCommands;

/// <summary>只读取本次目标的现有清单；不在 UAT 中另写一套身份过滤或依赖排序。</summary>
[Help("Emits the load order of one staged UE target without building its script crates.")]
[Help("Project=<Path>", "Project directory or .uproject.")]
[Help("Target=<Name>", "UE target name.")]
[Help("TargetType=<Type>", "Editor, Game (default), Client or Server.")]
[Help("Configuration=<Config>", "UE configuration; defaults to Development.")]
[Help("Platform=<Name>", "UE target platform.")]
[Help("Architecture=<Name>", "Single UE target architecture.")]
[Help("Output=<Path>", "Defaults to RurealLoadOrder.json in the runtime directory.")]
public class EmitLoadOrder : StageRureal
{
    protected override bool LoadOrderOnly => true;
}
