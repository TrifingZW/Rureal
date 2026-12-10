using System.IO;
using UnrealBuildTool;

/// <summary>Rureal 运行时模块的构建规则。</summary>
public class Rureal : ModuleRules
{
	public Rureal(ReadOnlyTargetRules target) : base(target)
	{
		PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;

		PublicDependencyModuleNames.Add("FieldNotification");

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
		if (!TryGetRustPlatform(Target.Platform, out string RustPlatform))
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

	/// <summary>
	/// Maps the UE target platform to the Rust staging directory name. The mapping
	/// follows the target identity, never the build host. Win64/x86_64 is the only
	/// platform certified by M5-05; the Mac and Linux names remain scaffolding for
	/// a future port and must not be read as certification.
	/// </summary>
	private static bool TryGetRustPlatform(UnrealTargetPlatform Platform, out string RustPlatform)
	{
		if (Platform == UnrealTargetPlatform.Win64)
		{
			RustPlatform = "Win64";
			return true;
		}
		if (Platform == UnrealTargetPlatform.Mac)
		{
			RustPlatform = "Mac";
			return true;
		}
		if (Platform == UnrealTargetPlatform.Linux)
		{
			RustPlatform = "Linux";
			return true;
		}
		RustPlatform = string.Empty;
		return false;
	}
}
