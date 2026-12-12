using UnrealBuildTool;

public class RurealAsyncBlueprint : ModuleRules
{
	public RurealAsyncBlueprint(ReadOnlyTargetRules target) : base(target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;

		PrivateDependencyModuleNames.AddRange(
			[
				"Core",
				"CoreUObject",
				"Engine",
				"BlueprintGraph",
				"Kismet",
				"KismetCompiler",
				"UnrealEd",
				"Rureal"
			]
		);
	}
}
