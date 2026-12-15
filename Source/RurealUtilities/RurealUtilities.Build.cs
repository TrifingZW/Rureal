using UnrealBuildTool;

/// <summary>Rureal 工具模块的构建规则。</summary>
public class RurealUtilities : ModuleRules
{
	public RurealUtilities(ReadOnlyTargetRules target) : base(target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;

		PrivateDependencyModuleNames.AddRange(
			[
				"Core",
				"Projects"
			]
		);
	}
}
