using UnrealBuildTool;

/// <summary>Rureal 编辑器模块的构建规则。</summary>
public class RurealEditor : ModuleRules
{
	public RurealEditor(ReadOnlyTargetRules target) : base(target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;

		PrivateDependencyModuleNames.AddRange(
			[
				"Core",
				"CoreUObject",
				"Engine",
				"UnrealEd",
				"MessageLog",
				"EditorSubsystem",
				"DirectoryWatcher",
				"AssetTools",
				"AssetRegistry",
				"BlueprintGraph",
				"GameplayTags",
				"EditorStyle",
				"EditorFramework",
				"InputCore",
				"Kismet",
				"KismetCompiler",
				"LevelEditor",
				"PlacementMode",
				"PluginBrowser",
				"Projects",
				"Settings",
				"SubobjectDataInterface",
				"SubobjectEditor",
				"ToolWidgets",
				"AppFramework",
				"DeveloperSettings",
				"ToolMenus",
				"Slate",
				"SlateCore",
				"Rureal",
				"RurealBinds",
				"RurealUtilities"
			]
		);
	}
}
