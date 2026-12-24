using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using EpicGames.Core;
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

		        WriteTargetRequest();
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

	    private void WriteTargetRequest()
	    {
	        if (Target.ProjectFile == null || Target.bGenerateProjectFiles || string.IsNullOrEmpty(Target.Name))
	        {
	            return;
	        }

	        string ProjectDirectory = Target.ProjectFile.Directory.FullName;
	        string RequestDirectory = Path.Combine(
	            ProjectDirectory,
	            "Intermediate",
	            "Rureal",
	            "Targets",
	            EncodePathComponent(Target.Name));
	        string RequestPath = Path.Combine(RequestDirectory, "BuildRequest.json");
	        Dictionary<string, string> Request = new()
	        {
	            ["targetName"] = Target.Name,
	            ["targetType"] = Target.Type.ToString(),
	            ["configuration"] = Target.Configuration.ToString(),
	            ["platform"] = Target.Platform.ToString(),
	            ["architecture"] = Target.Architecture.ToString(),
	        };
	        // 默认生成并校验目标级绑定工作区；RUREAL_BINDINGS_WORKSPACE 可显式覆盖路径。
	        string BindingsWorkspace = Environment.GetEnvironmentVariable("RUREAL_BINDINGS_WORKSPACE");
	        if (string.IsNullOrWhiteSpace(BindingsWorkspace))
	        {
	            BindingsWorkspace = Path.Combine("Intermediate", "Rureal", "Bindings");
	        }
	        Request["bindingsWorkspace"] = Path.IsPathRooted(BindingsWorkspace)
	            ? Path.GetFullPath(BindingsWorkspace)
	            : Path.Combine(ProjectDirectory, BindingsWorkspace);
	        string Json = SerializeRequest(Request);
	        byte[] Content = Encoding.UTF8.GetBytes(Json);
	        if (File.Exists(RequestPath) && File.ReadAllBytes(RequestPath).AsSpan().SequenceEqual(Content))
	        {
	            ExternalDependencies.Add(RequestPath);
	            return;
	        }

	        Directory.CreateDirectory(RequestDirectory);
	        string TempPath = Path.Combine(
	            RequestDirectory,
	            $".BuildRequest.json.{Environment.ProcessId}.{Guid.NewGuid():N}.tmp");
	        try
	        {
	            File.WriteAllBytes(TempPath, Content);
	            File.Move(TempPath, RequestPath, overwrite: true);
	        }
	        finally
	        {
	            if (File.Exists(TempPath))
	            {
	                File.Delete(TempPath);
	            }
	        }
	        ExternalDependencies.Add(RequestPath);
	    }

	    // 规则程序集是在 UBT 进程内动态编译并加载的：直接引用 System.Text.Json 会
	    // 把编译时解析到的程序集版本（例如本机全局 .NET 11 提供的 11.0.0.0）写进规则
	    // 程序集，而 UBT 运行在自带的 .NET 10 运行时上，加载时找不到该版本。
	    // 这里改用 UBT 自带、与运行时同版本的 EpicGames.Core.JsonWriter。
	    private static string SerializeRequest(Dictionary<string, string> Request)
	    {
	        using StringWriter Buffer = new();
	        Buffer.NewLine = "\n";
	        using (JsonWriter Writer = new(Buffer, leaveOpen: true))
	        {
	            Writer.WriteObjectStart();
	            foreach (KeyValuePair<string, string> Entry in Request)
	            {
	                Writer.WriteValue(Entry.Key, Entry.Value);
	            }
	            Writer.WriteObjectEnd();
	        }
	        Buffer.Write('\n');
	        return Buffer.ToString();
	    }

	    private const string GeneratedMarkerFileName = ".rureal-generated";

	    private void ConfigureGeneratedGlue()
	    {
	        string ProjectDirectory = Target.ProjectFile?.Directory.FullName;
	        if (string.IsNullOrEmpty(ProjectDirectory) || string.IsNullOrEmpty(Target.Name))
	        {
	            return;
	        }

	        // UBT 5.9 在 UEBuildModule.CreateDirectoryHashSet 中只保留构造时真实存在的
	        // 目录；不存在会 warning 并丢弃 PrivateIncludePaths。规则求值早于 UHT，
	        // 因此必须在登记前程序化创建包含根，不能依赖稍后的胶水生成或手工建目录。
	        string GeneratedRoot = Path.Combine(ProjectDirectory, "Intermediate", "Rureal", "Generated");
	        Directory.CreateDirectory(GeneratedRoot);
	        PrivateIncludePaths.Add(GeneratedRoot);

	        string GeneratedTarget = Path.Combine(GeneratedRoot, EncodePathComponent(Target.Name));
	        Directory.CreateDirectory(GeneratedTarget);
	        PrivateIncludePaths.Add(GeneratedTarget);

	        string Aggregate = Path.Combine(GeneratedTarget, "RurealGeneratedGlue.inl");
	        string Marker = Path.Combine(GeneratedTarget, GeneratedMarkerFileName);
	        if (File.Exists(Aggregate))
	        {
	            ExternalDependencies.Add(Aggregate);
	            if (!File.Exists(Marker) || File.ReadAllText(Marker) != Target.Name + "\n")
	            {
	                File.WriteAllText(Marker, Target.Name + "\n");
	            }
	        }
	        else if (File.Exists(Marker) && !Target.bGenerateProjectFiles)
	        {
	            // 标记只会在胶水成功生成后写入；标记仍在但聚合文件消失时拒绝
	            // 静默走无胶水分支，明确要求重新运行 UHT/清理陈旧标记。
	            throw new BuildException(
	                $"Rureal generated glue is missing at '{Aggregate}' for target '{Target.Name}' after a previous " +
	                "generation. Rerun UnrealHeaderTool to regenerate the glue, or delete the stale " +
	                $"'{Marker}' marker to force a clean regeneration; refusing to compile a host without generated glue.");
	        }
	        if (Directory.Exists(GeneratedTarget))
	        {
	            foreach (string GlueFile in Directory.EnumerateFiles(
	                GeneratedTarget, "RurealGeneratedGlue.inl", SearchOption.AllDirectories))
	            {
	                if (!string.Equals(GlueFile, Aggregate, StringComparison.OrdinalIgnoreCase))
	                {
	                    ExternalDependencies.Add(GlueFile);
	                }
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
	        if (Encoded.Length == 0)
	        {
	            Encoded.Append("%00");
	        }
	        return Encoded.ToString();
	    }
}
