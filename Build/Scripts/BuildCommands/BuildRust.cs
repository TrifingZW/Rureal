using AutomationTool;

namespace Rureal.Automation.BuildCommands;

/// <summary>
/// 兼容入口：与 <see cref="StageRureal"/> 使用同一套参数和实现。
/// </summary>
[Help("Builds and stages the project's Rureal Rust modules using cargo xtask.")]
public class BuildRust : StageRureal
{
}
