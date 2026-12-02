using System.IO;
using UnrealBuildTool;

/// <summary>Rureal 运行时模块的构建规则。</summary>
public class Rureal : ModuleRules
{
	public Rureal(ReadOnlyTargetRules target) : base(target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;

		PrivateDependencyModuleNames.AddRange(
			[
				"Core",
				"CoreUObject",
				"Engine",
				"DeveloperSettings",
				"EnhancedInput",
				"GameplayTags",
				"InputCore",
				"Json",
				"Projects",
				"SlateCore",
				"UMG",
				"RurealBinds",
				"RurealUtilities"
			]
		);

		StageRustRuntime();
	}

	private void StageRustRuntime()
	{
		string RustPlatform = string.Empty;
		if (Target.Platform == UnrealTargetPlatform.Win64)
		{
			RustPlatform = "Win64";
		}
		else if (Target.Platform == UnrealTargetPlatform.Mac)
		{
			RustPlatform = "Mac";
		}
		else if (Target.Platform == UnrealTargetPlatform.Linux)
		{
			RustPlatform = "Linux";
		}
		if (string.IsNullOrEmpty(RustPlatform))
		{
			return;
		}

		if (Target.ProjectFile == null)
		{
			return;
		}

		// Wildcard 在 staging 时展开；Rust 模块由插件 PostBuildSteps 在该阶段生成，
		// 因此首次构建时目录可能尚不存在。
		string RuntimePattern = Path.Combine(
			"$(ProjectDir)",
			"Binaries",
			"Rust",
			RustPlatform,
			"*");
		RuntimeDependencies.Add(RuntimePattern, StagedFileType.NonUFS);
	}
}
