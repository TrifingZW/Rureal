using System.IO;
using UnrealBuildTool;

/// <summary>Editor-only automation and fixture support for the Rureal plugin.</summary>
public class RurealTests : ModuleRules
{
	public RurealTests(ReadOnlyTargetRules Target) : base(Target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;
		ShadowVariableWarningLevel = WarningLevel.Off;

		PrivateDependencyModuleNames.AddRange(
			[
				"Core",
				"CoreUObject",
				"Engine",
				"UnrealEd",
				"Rureal",
				"RurealBinds",
				"RurealUtilities",
				"RurealEditor",
				"RurealAsyncBlueprint",
				"AssetTools",
				"AssetRegistry",
				"BlueprintGraph",
				"ClassViewer",
				"DeveloperSettings",
				"EditorFramework",
				"EditorStyle",
				"EditorSubsystem",
				"GameplayTags",
				"InputCore",
				"Kismet",
				"KismetCompiler",
				"LevelEditor",
				"NetCore",
				"MessageLog",
				"PlacementMode",
				"PluginBrowser",
				"Projects",
				"Settings",
				"Slate",
				"SlateCore",
				"SubobjectDataInterface",
				"SubobjectEditor",
				"ToolMenus",
				"ToolWidgets",
				"AppFramework"
			]
		);

		PrivateIncludePaths.Add(Path.Combine(ModuleDirectory, "Private"));
		string SourceRoot = Path.GetFullPath(Path.Combine(ModuleDirectory, ".."));
		PrivateIncludePaths.Add(Path.Combine(SourceRoot, "Rureal", "Private"));
		PrivateIncludePaths.Add(Path.Combine(SourceRoot, "RurealEditor", "Private"));
	}
}
