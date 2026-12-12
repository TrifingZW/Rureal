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
				"NetCore",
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
		if (Target.ProjectFile == null || Target.bGenerateProjectFiles)
		{
			return;
		}

		string Workspace = Path.Combine(Target.ProjectFile.Directory.FullName, "Rust", "Cargo.toml");
		if (!File.Exists(Workspace))
		{
			return;
		}
		ExternalDependencies.Add(Workspace);
		if (Target.Architectures.bIsMultiArch ||
			(Target.Architecture != UnrealArch.X64 && Target.Architecture != UnrealArch.Arm64))
		{
			throw new BuildException("Rureal requires a single x64 or arm64 target architecture.");
		}

		// UBT 在 post-build 前展开通配符。目录下还可能有其它配置、目标和旧库，
		// 不可让 UAT 打包整个目录；xtask 只给实际的收据追加本模块的两个 NonUFS 项。
		bool HasArmSubdirectory = Target.Architecture == UnrealArch.Arm64 &&
			(Target.Platform == UnrealTargetPlatform.Win64 || Target.Platform == UnrealTargetPlatform.Mac);
		string Runtime = $"Binaries/Rust/{Target.Platform}" + (HasArmSubdirectory ? "/arm64" : "");
		AdditionalPropertiesForReceipt.Add("RurealRuntime", Runtime);
	}
}
