using System;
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
		ConfigureGeneratedGlue();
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

	private void ConfigureGeneratedGlue()
	{
		string ProjectDirectory = Target.ProjectFile?.Directory.FullName;
		if (string.IsNullOrEmpty(ProjectDirectory) || string.IsNullOrEmpty(Target.Name))
		{
			return;
		}

		string GeneratedRoot = Path.Combine(ProjectDirectory, "Intermediate", "Rureal", "Generated");
		if (!Directory.Exists(GeneratedRoot))
		{
			return;
		}
		PrivateIncludePaths.Add(GeneratedRoot);

		string GeneratedTarget = Path.Combine(GeneratedRoot, EncodePathComponent(Target.Name));
		if (!Directory.Exists(GeneratedTarget))
		{
			return;
		}
		PrivateIncludePaths.Add(GeneratedTarget);

		string Aggregate = Path.Combine(GeneratedTarget, "RurealGeneratedGlue.inl");
		if (File.Exists(Aggregate))
		{
			ExternalDependencies.Add(Aggregate);
		}
		foreach (string GlueFile in Directory.EnumerateFiles(
			GeneratedTarget, "RurealGeneratedGlue.inl", SearchOption.AllDirectories))
		{
			if (!string.Equals(GlueFile, Aggregate, StringComparison.OrdinalIgnoreCase))
			{
				ExternalDependencies.Add(GlueFile);
			}
		}
	}

	/** 与 rureal-codegen 的路径组件编码保持一致，避免非安全字符影响包含路径。 */
	private static string EncodePathComponent(string Component)
	{
		System.Text.StringBuilder Encoded = new(Component.Length);
		foreach (byte Value in System.Text.Encoding.UTF8.GetBytes(Component))
		{
			char Character = (char)Value;
			if ((Character >= 'A' && Character <= 'Z') ||
				(Character >= 'a' && Character <= 'z') ||
				(Character >= '0' && Character <= '9') ||
				Character == '_' || Character == '-')
			{
				Encoded.Append(Character);
			}
			else
			{
				Encoded.Append('%').Append(Value.ToString("X2"));
			}
		}
		return Encoded.ToString();
	}
}
