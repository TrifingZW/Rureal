using UnrealBuildTool;

/// <summary>Rureal 扁平 C API 注册表模块的构建规则。</summary>
public class RurealBinds : ModuleRules
{
	public RurealBinds(ReadOnlyTargetRules target) : base(target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;

		PrivateDependencyModuleNames.AddRange(
			[
				"Core"
			]
		);
	}
}
