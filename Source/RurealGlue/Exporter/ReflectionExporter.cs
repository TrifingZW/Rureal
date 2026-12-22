using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Threading;
using EpicGames.Core;
using EpicGames.UHT.Types;
using EpicGames.UHT.Utils;

namespace RurealGlue.Exporter;

/// <summary>
/// 遍历 UHT 会话中的全部包，为每个模块写入 Rureal IR v2 JSON（schema v3）。
///
/// 导出内容包含规范类型路径、TypeShape、显式能力、镜像布局证明、外部类型声明、
/// 引擎身份与诊断；不可表达的成员以显式 Unsupported 形状和能力标记隔离。
/// </summary>
internal static class ReflectionExporter
{
    private const uint PropertyEdit = 1;
    private const uint PropertyBlueprintVisible = 2;
    private const uint PropertyBlueprintReadOnly = 4;
    private const uint PropertyBlueprintAssignable = 16;
    private const uint PropertyReplicated = 32;
    private const uint PropertyAdvancedDisplay = 512;
    private const uint PropertyExposeOnSpawn = 1024;
    private const uint PropertySaveGame = 2048;
    private const uint PropertyTransient = 4096;
    private const uint PropertyDuplicateTransient = 8192;
    private const uint PropertyNoClear = 16384;
    private const uint PropertyFieldNotify = 32768;
    private const uint PropertyBlueprintInternalUseOnly = 65536;
    private const uint PropertyConfig = 1 << 17;
    private const uint PropertyInstanced = 1 << 18;
    private const uint PropertyExport = 1 << 19;
    private const uint PropertyEditFixedSize = 1 << 20;
    private const uint PropertyEditConst = 1 << 21;
    private const uint PropertyAssetRegistrySearchable = 1 << 22;

    private static readonly string[] ParameterDirections = LoadParameterDirections();

    private static readonly string[] WildcardMetadataKeys =
    [
        "CustomStructureParam",
        "ArrayParm",
        "ArrayTypeDependentParams",
        "MapParam",
        "MapKeyParam",
        "MapValueParam",
        "SetParam",
    ];

    /// <summary>
    /// 可按字节镜像的结构体白名单。
    ///
    /// UHT 属性无法自证隐藏字段、编辑器字段与位域的真实布局，因此任意数值结构体
    /// 都无法保证内存布局一致；仅镜像经过验证的定长数学与值类型。嵌套的按值
    /// 结构体字段同样必须落在白名单内（递归验证），否则整个结构体不参与镜像。
    /// </summary>
    private static readonly HashSet<string> MirroredStructNames = new(StringComparer.Ordinal)
    {
        "FVector",
        "FVector2D",
        "FVector4",
        "FVector2f",
        "FVector3f",
        "FVector4f",
        "FRotator",
        "FRotator3f",
        "FQuat",
        "FQuat4f",
        "FMatrix",
        "FMatrix44f",
        "FPlane",
        "FPlane4f",
        "FLinearColor",
        "FColor",
        "FIntPoint",
        "FIntVector",
        "FIntVector4",
        "FSphere",
        "FSphere3f",
        "FTwoVectors",
        "FFrameNumber",
        "FFrameRate",
        "FTimespan",
    };

    /// <summary>
    /// 引擎强制对齐与 Rust 自然对齐不一致的镜像结构体；UHT 元数据不携带
    /// C++ 的 alignas/GetMinAlignment，因此在这里记录。
    /// </summary>
    private static readonly Dictionary<string, uint> MirroredStructAlignments = new(StringComparer.Ordinal)
    {
        ["FColor"] = 4,
        ["FMatrix"] = 16,
        ["FMatrix44f"] = 16,
        ["FPlane"] = 16,
        ["FPlane4f"] = 16,
        ["FQuat"] = 16,
        ["FQuat4f"] = 16,
        ["FVector4"] = 16,
        ["FVector4f"] = 16,
    };

    /// <summary>
    /// 显式声明的镜像夹具标记：非白名单结构体仅在声明了该 USTRUCT 元数据、且自身
    /// 布局可验证（无基类，恰好两个 int32 字段）时才参与镜像。夹具识别不再依赖
    /// 项目名、构建目标名或固定脚本路径。
    /// </summary>
    private const string MirrorFixtureMetadataKey = "RurealMirrorFixture";

    private const string ExportLockFileName = ".rureal-export.lock";
    private const int ExportLockRetryMilliseconds = 100;

    private static readonly TimeSpan ExportLockTimeout = TimeSpan.FromMinutes(5);
    private static readonly object ExportLock = new();

    public static void Export(IUhtExportFactory Factory)
    {
        // 第一层：同一进程内的多个 UHT 会话。FileShare.None 对同进程的第二次打开同样失败，
        // 因此必须先在此串行化，避免同进程会话互相等待跨进程锁直到超时。
        lock (ExportLock)
        {
            RunExport(Factory);
        }
    }

    private static void RunExport(IUhtExportFactory Factory)
    {
        ExportCorpus Corpus = Collect(Factory);

        string OutputDirectory = Path.Combine(
            Factory.Session.ProjectDirectory!,
            "Intermediate",
            "Rureal",
            "Reflection");
        Directory.CreateDirectory(OutputDirectory);

        // 第二层：不同 UHT 进程可能写入同一输出目录；文件锁覆盖本轮导出与陈旧清理的全过程。
        using FileStream CrossProcessLock = AcquireCrossProcessLock(OutputDirectory);
        HashSet<string> WrittenModules = new(StringComparer.Ordinal);
        List<SchemaShardRecord> WrittenShards = [];

        foreach (IGrouping<string, UhtPackage> Module in Corpus.Packages
                     .GroupBy(GetModuleShortName, StringComparer.Ordinal)
                     .OrderBy(Group => Group.Key, StringComparer.Ordinal))
        {
            string ModuleName = Module.Key;
            HashSet<UhtPackage> ModulePackages = new(Module, ReferenceEqualityComparer.Instance);
            List<UhtClass> Classes = Corpus.Classes
                .Where(Class => ModulePackages.Contains(Class.Package))
                .ToList();
            List<UhtScriptStruct> Structs = Corpus.Structs
                .Where(Struct => ModulePackages.Contains(Struct.Package))
                .ToList();
            List<UhtEnum> Enums = Corpus.Enums
                .Where(Enum => ModulePackages.Contains(Enum.Package))
                .ToList();

            if (Classes.Count == 0 && Structs.Count == 0 && Enums.Count == 0)
            {
                continue;
            }

            byte[] Json = BuildModuleJson(Factory, ModuleName, Classes, Structs, Enums);
            string ShardName = $"{ModuleName}.rureal.json";
            WriteIfChanged(Path.Combine(OutputDirectory, ShardName), Json);
            WrittenModules.Add(ModuleName);
            WrittenShards.Add(new SchemaShardRecord(ShardName, Sha256Hex(Json)));
        }

        // 类型被移除或模块不再参与导出时，删除上一轮的陈旧 JSON。
        foreach (string Existing in Directory.EnumerateFiles(OutputDirectory, "*.rureal.json").ToList())
        {
            string ModuleName = Path.GetFileNameWithoutExtension(Existing);
            ModuleName = ModuleName[..^(".rureal".Length)];
            if (!WrittenModules.Contains(ModuleName))
            {
                File.Delete(Existing);
            }
        }

        if (WrittenShards.Count > 0)
        {
            WriteSchemaIdentity(
                Path.Combine(OutputDirectory, ReflectionSpecs.SchemaIdentityFile),
                WrittenShards);
        }
    }

    private static FileStream AcquireCrossProcessLock(string OutputDirectory)
    {
        string LockPath = Path.Combine(OutputDirectory, ExportLockFileName);
        DateTime Deadline = DateTime.UtcNow + ExportLockTimeout;
        while (true)
        {
            try
            {
                return new FileStream(
                    LockPath,
                    FileMode.OpenOrCreate,
                    FileAccess.ReadWrite,
                    FileShare.None);
            }
            catch (IOException Exception)
            {
                if (DateTime.UtcNow >= Deadline)
                {
                    throw new IOException(
                        $"Timed out after {ExportLockTimeout.TotalSeconds:F0} seconds acquiring '{LockPath}'. " +
                        $"Output directory: '{OutputDirectory}'. Last error: {Exception.Message}",
                        Exception);
                }

                Thread.Sleep(ExportLockRetryMilliseconds);
            }
        }
    }

    private sealed class ExportCorpus
    {
        public required List<UhtPackage> Packages { get; init; }
        public required List<UhtClass> Classes { get; init; }
        public required List<UhtScriptStruct> Structs { get; init; }
        public required List<UhtEnum> Enums { get; init; }
    }

    private static ExportCorpus Collect(IUhtExportFactory Factory)
    {
        List<UhtPackage> Packages = [];
        List<UhtClass> Classes = [];
        List<UhtScriptStruct> Structs = [];
        List<UhtEnum> Enums = [];
        HashSet<UhtType> Visited = new(ReferenceEqualityComparer.Instance);

        foreach (UhtModule Module in Factory.Session.Modules)
        {
            foreach (UhtPackage Package in Module.Packages)
            {
                if (!Packages.Contains(Package))
                {
                    Packages.Add(Package);
                }

                foreach (UhtType Child in Package.Children)
                {
                    Walk(Child, Classes, Structs, Enums, Visited);
                }
            }
        }

        // 镜像结构体的按值字段必须各自拥有布局定义；补齐被引用但未进入遍历的结构体，
        // 使导出的递归布局闭合，而不是留下无法解析的类型路径。
        HashSet<UhtScriptStruct> CollectedStructs = new(Structs, ReferenceEqualityComparer.Instance);
        HashSet<UhtPackage> CollectedPackages = new(Packages, ReferenceEqualityComparer.Instance);
        for (int Index = 0; Index < Structs.Count; ++Index)
        {
            foreach (UhtScriptStruct Nested in EnumerateMirrorStructFields(Structs[Index]))
            {
                if (!IsMirrorableStruct(Nested) || !CollectedStructs.Add(Nested))
                {
                    continue;
                }

                Structs.Add(Nested);
                if (CollectedPackages.Add(Nested.Package))
                {
                    Packages.Add(Nested.Package);
                }
            }
        }

        return new ExportCorpus
        {
            Packages = Packages,
            Classes = Classes,
            Structs = Structs,
            Enums = Enums,
        };
    }

    /// <summary>镜像结构体按值字段的目标类型；基类字段先行，与布局顺序一致。</summary>
    private static IEnumerable<UhtScriptStruct> EnumerateMirrorStructFields(UhtScriptStruct Struct)
    {
        UhtScriptStruct? Current = Struct;
        while (Current != null)
        {
            foreach (UhtProperty Property in Current.Properties)
            {
                if (Property is UhtStructProperty { ScriptStruct: { } Nested })
                {
                    yield return Nested;
                }
            }

            Current = Current.Super as UhtScriptStruct;
        }
    }

    private static void Walk(
        UhtType Type,
        List<UhtClass> Classes,
        List<UhtScriptStruct> Structs,
        List<UhtEnum> Enums,
        HashSet<UhtType> Visited)
    {
        if (!Visited.Add(Type))
        {
            return;
        }

        switch (Type)
        {
            // `NativeInterface` 是 UINTERFACE 的 I 前缀影子类，不是运行时 UClass；
            // 导出它会与 `U` 类产生同一反射路径。
            case UhtClass Class when Class.ClassType is UhtClassType.Class or UhtClassType.Interface
                && !string.IsNullOrEmpty(Class.EngineName):
                Classes.Add(Class);
                break;
            case UhtScriptStruct Struct when !string.IsNullOrEmpty(Struct.EngineName)
                && IsMirrorableStruct(Struct):
                Structs.Add(Struct);
                break;
            case UhtEnum Enum when !string.IsNullOrEmpty(Enum.EngineName):
                Enums.Add(Enum);
                break;
        }

        foreach (UhtType Child in Type.Children)
        {
            Walk(Child, Classes, Structs, Enums, Visited);
        }
    }

    private static bool IsInterface(UhtClass Class)
    {
        return Class.ClassType == UhtClassType.Interface
            || (Class.ClassFlags & EClassFlags.Interface) != 0;
    }

    private static string GetModuleShortName(UhtPackage Package)
    {
        string SourceName = Package.SourceName;
        int Separator = Math.Max(SourceName.LastIndexOf('/'), SourceName.LastIndexOf('.'));
        return Separator >= 0 ? SourceName[(Separator + 1)..] : SourceName;
    }

    /// <summary>
    /// 显式标记的镜像夹具：布局本身可验证，因此不再依赖项目名、目标名或固定脚本路径。
    /// </summary>
    private static bool IsMirrorFixtureStruct(UhtScriptStruct Struct)
        => Struct.Super == null
            && Struct.MetaData.ContainsKey(MirrorFixtureMetadataKey)
            && Struct.Properties.Count() == 2
            && Struct.Properties.All(Property => Property is UhtIntProperty);

    /// <summary>
    /// 仅镜像字段全为定长数值或已验证嵌套数值结构体的结构体；位域布尔、引用字段、
    /// 匿名字段与容器会破坏布局。
    /// </summary>
    private static bool IsMirrorableStruct(UhtScriptStruct Struct)
        => IsMirrorableStruct(Struct, new HashSet<UhtScriptStruct>(ReferenceEqualityComparer.Instance));

    private static bool IsMirrorableStruct(UhtScriptStruct Struct, HashSet<UhtScriptStruct> Active)
    {
        // 值类型不能真正自引用；遇到环（损坏的头文件缓存）时按不可镜像处理。
        if (!Active.Add(Struct))
        {
            return false;
        }

        try
        {
            if ((!MirroredStructNames.Contains(Struct.SourceName) && !IsMirrorFixtureStruct(Struct))
                || !Struct.Properties.Any())
            {
                return false;
            }

            if (Struct.Super != null
                && (Struct.Super is not UhtScriptStruct BaseStruct || !IsMirrorableStruct(BaseStruct, Active)))
            {
                return false;
            }

            bool NestedStructIsMirrorable(UhtScriptStruct Nested) => IsMirrorableStruct(Nested, Active);

            foreach (UhtProperty Property in Struct.Properties)
            {
                // 匿名字段会从 JSON 布局中消失，后续字段偏移随之错误。
                if (string.IsNullOrEmpty(Property.SourceName)
                    || !string.IsNullOrEmpty(Property.ArrayDimensions)
                    || !TypeMapping.IsMirrorField(Property, NestedStructIsMirrorable))
                {
                    return false;
                }
            }

            return true;
        }
        finally
        {
            Active.Remove(Struct);
        }
    }

    private readonly record struct SchemaShardRecord(string Name, string Hash);
    private readonly record struct TypeKeyRecord(string Path, string ShortName);
    private readonly record struct FieldOffsetRecord(string Name, uint Offset, uint Size);
    private readonly record struct MirrorLayout(uint Size, uint Align, List<FieldOffsetRecord> Fields);
    private readonly record struct EngineIdentityRecord(
        string Version,
        string Target,
        string Configuration,
        string Platform,
        string Architecture,
        string Module);
    private readonly record struct ExternalTypeRecord(string Path, string ShortName, ExportNominalKind Kind);
    private readonly record struct ExportDiagnosticRecord(
        string Code,
        string Message,
        TypeKeyRecord? TypeKey,
        string? Member);

    private enum ExportNominalKind
    {
        Class,
        Interface,
        Struct,
        Enum,
        Delegate,
        Builtin,
    }

    private sealed class ExportContext
    {
        public ExportContext(
            string ModuleName,
            EngineIdentityRecord Engine,
            Dictionary<string, ExportNominalKind> DefinedTypes)
        {
            this.ModuleName = ModuleName;
            this.Engine = Engine;
            this.DefinedTypes = DefinedTypes;
        }

        public string ModuleName { get; }
        public EngineIdentityRecord Engine { get; }
        public Dictionary<string, ExportNominalKind> DefinedTypes { get; }
        public Dictionary<string, ExternalTypeRecord> ExternalTypes { get; } = new(StringComparer.Ordinal);
        public List<ExportDiagnosticRecord> Diagnostics { get; } = [];

        public void RecordReference(UhtType? Type, ExportNominalKind Kind)
        {
            if (Type == null)
            {
                return;
            }

            string Path = GetPath(Type);
            if (DefinedTypes.ContainsKey(Path))
            {
                return;
            }

            if (ExternalTypes.TryGetValue(Path, out ExternalTypeRecord Existing))
            {
                if (Existing.Kind != Kind)
                {
                    // 会话中同一个反射路径可能同时作为类引用与接口引用出现；
                    // 保留更具体的接口类别，其余情况以 Class 作为外部引用类别。
                    ExportNominalKind Resolved = Existing.Kind == ExportNominalKind.Interface || Kind == ExportNominalKind.Interface
                        ? ExportNominalKind.Interface
                        : Existing.Kind == ExportNominalKind.Class || Kind == ExportNominalKind.Class
                            ? ExportNominalKind.Class
                            : Existing.Kind;
                    ExternalTypes[Path] = Existing with { Kind = Resolved };
                }
                return;
            }

            ExternalTypes[Path] = new ExternalTypeRecord(Path, GetShortName(Path), Kind);
        }

        public void AddDiagnostic(string Code, string Message, TypeKeyRecord? TypeKey, string? Member)
        {
            Diagnostics.Add(new ExportDiagnosticRecord(Code, Message, TypeKey, Member));
        }
    }

    private static byte[] BuildModuleJson(
        IUhtExportFactory Factory,
        string Module,
        List<UhtClass> Classes,
        List<UhtScriptStruct> Structs,
        List<UhtEnum> Enums)
    {
        EngineIdentityRecord Engine = BuildEngineIdentity(Factory, Module);
        Dictionary<string, ExportNominalKind> DefinedTypes = new(StringComparer.Ordinal);
        foreach (UhtClass Class in Classes)
        {
            DefinedTypes[GetPath(Class)] = IsInterface(Class) ? ExportNominalKind.Interface : ExportNominalKind.Class;
        }
        foreach (UhtScriptStruct Struct in Structs)
        {
            DefinedTypes[GetPath(Struct)] = ExportNominalKind.Struct;
        }
        foreach (UhtEnum Enum in Enums)
        {
            DefinedTypes[GetPath(Enum)] = ExportNominalKind.Enum;
        }

        ExportContext Context = new(Module, Engine, DefinedTypes);

        using var Stream = new MemoryStream();
        using (var Writer = new Utf8JsonWriter(Stream, new JsonWriterOptions
        {
            Indented = true,
            Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
        }))
        {
            Writer.WriteStartObject();
            Writer.WriteNumber("schemaVersion", ReflectionSpecs.SchemaVersion);
            Writer.WriteNumber("irVersion", ReflectionSpecs.IrVersion);
            Writer.WriteString("exporterVersion", ReflectionSpecs.ExporterVersion);
            WriteEngineIdentity(Writer, Engine);
            WriteCapabilitiesManifest(Writer, Context);

            List<(string Path, Action<Utf8JsonWriter> Write)> TypeEntries = [];
            foreach (UhtClass Class in Classes)
            {
                UhtClass Captured = Class;
                TypeEntries.Add((GetPath(Captured), W => WriteClass(W, Captured, Context)));
            }
            foreach (UhtScriptStruct Struct in Structs)
            {
                UhtScriptStruct Captured = Struct;
                TypeEntries.Add((GetPath(Captured), W => WriteStruct(W, Captured, Context)));
            }
            foreach (UhtEnum Enum in Enums)
            {
                UhtEnum Captured = Enum;
                TypeEntries.Add((GetPath(Captured), W => WriteEnum(W, Captured)));
            }

            Writer.WriteStartArray("types");
            foreach ((string _, Action<Utf8JsonWriter> Write) in TypeEntries.OrderBy(Item => Item.Path, StringComparer.Ordinal))
            {
                Write(Writer);
            }
            Writer.WriteEndArray();

            Writer.WriteStartArray("externalTypes");
            foreach (ExternalTypeRecord External in Context.ExternalTypes.Values.OrderBy(Item => Item.Path, StringComparer.Ordinal))
            {
                WriteExternalType(Writer, External);
            }
            Writer.WriteEndArray();

            Writer.WriteStartArray("diagnostics");
            foreach (ExportDiagnosticRecord Diagnostic in Context.Diagnostics
                         .OrderBy(Item => Item.Code, StringComparer.Ordinal)
                         .ThenBy(Item => Item.TypeKey?.Path ?? string.Empty, StringComparer.Ordinal)
                         .ThenBy(Item => Item.Member ?? string.Empty, StringComparer.Ordinal)
                         .ThenBy(Item => Item.Message, StringComparer.Ordinal))
            {
                WriteDiagnostic(Writer, Diagnostic);
            }
            Writer.WriteEndArray();

            Writer.WriteEndObject();
        }

        return Stream.ToArray();
    }

    private static EngineIdentityRecord BuildEngineIdentity(IUhtExportFactory Factory, string Module)
    {
        string Version = Factory.Session.EngineVersion.ToString();
        if (string.IsNullOrWhiteSpace(Version) || Version == "0.0.0")
        {
            Version = "unknown";
        }
        string Target = Factory.Session.Manifest?.TargetName ?? string.Empty;
        if (string.IsNullOrWhiteSpace(Target))
        {
            Target = "UnknownTarget";
        }
        (string Configuration, string Platform, string Architecture) = ResolveBuildContext();
        return new EngineIdentityRecord(Version, Target, Configuration, Platform, Architecture, Module);
    }

    private static (string Configuration, string Platform, string Architecture) ResolveBuildContext()
    {
        string? Configuration = Environment.GetEnvironmentVariable("RUREAL_EXPORT_CONFIGURATION");
        string? Platform = Environment.GetEnvironmentVariable("RUREAL_EXPORT_PLATFORM");
        string? Architecture = Environment.GetEnvironmentVariable("RUREAL_EXPORT_ARCHITECTURE");

        foreach (string Argument in Environment.GetCommandLineArgs())
        {
            string Value = Argument.Trim();
            if (string.IsNullOrEmpty(Value) || Value.StartsWith('-') || Value.Contains('/') || Value.Contains('\\'))
            {
                continue;
            }
            if (Configuration == null && TryCanonicalConfiguration(Value, out string MatchedConfiguration))
            {
                Configuration = MatchedConfiguration;
            }
            if (Platform == null && TryCanonicalPlatform(Value, out string MatchedPlatform))
            {
                Platform = MatchedPlatform;
            }
            if (Architecture == null && TryCanonicalArchitecture(Value, out string MatchedArchitecture))
            {
                Architecture = MatchedArchitecture;
            }
        }

        if (Platform == null)
        {
            Platform = OperatingSystem.IsWindows() ? "Win64" : OperatingSystem.IsMacOS() ? "Mac" : "Linux";
        }
        if (Architecture == null)
        {
            Architecture = RuntimeInformation.ProcessArchitecture switch
            {
                System.Runtime.InteropServices.Architecture.X64 => "x64",
                System.Runtime.InteropServices.Architecture.Arm64 => "arm64",
                _ => "unknown",
            };
        }
        Configuration ??= "Unknown";
        return (Configuration, Platform, Architecture);
    }

    private static bool TryCanonicalConfiguration(string Value, out string Canonical)
    {
        foreach (string Candidate in new[] { "Debug", "DebugGame", "Development", "Shipping", "Test" })
        {
            if (Value.Equals(Candidate, StringComparison.OrdinalIgnoreCase))
            {
                Canonical = Candidate;
                return true;
            }
        }
        Canonical = string.Empty;
        return false;
    }

    private static bool TryCanonicalPlatform(string Value, out string Canonical)
    {
        foreach (string Candidate in new[] { "Win64", "Mac", "Linux", "LinuxArm64" })
        {
            if (Value.Equals(Candidate, StringComparison.OrdinalIgnoreCase))
            {
                Canonical = Candidate;
                return true;
            }
        }
        Canonical = string.Empty;
        return false;
    }

    private static bool TryCanonicalArchitecture(string Value, out string Canonical)
    {
        if (Value.Equals("x64", StringComparison.OrdinalIgnoreCase) || Value.Equals("x86_64", StringComparison.OrdinalIgnoreCase)
            || Value.Equals("amd64", StringComparison.OrdinalIgnoreCase))
        {
            Canonical = "x64";
            return true;
        }
        if (Value.Equals("arm64", StringComparison.OrdinalIgnoreCase) || Value.Equals("aarch64", StringComparison.OrdinalIgnoreCase))
        {
            Canonical = "arm64";
            return true;
        }
        Canonical = string.Empty;
        return false;
    }

    private static void WriteEngineIdentity(Utf8JsonWriter Writer, EngineIdentityRecord Engine)
    {
        Writer.WriteStartObject("engine");
        Writer.WriteString("version", Engine.Version);
        Writer.WriteString("target", Engine.Target);
        Writer.WriteString("configuration", Engine.Configuration);
        Writer.WriteString("platform", Engine.Platform);
        Writer.WriteString("architecture", Engine.Architecture);
        Writer.WriteString("module", Engine.Module);
        Writer.WriteEndObject();
    }

    private static void WriteCapabilitiesManifest(Utf8JsonWriter Writer, ExportContext Context)
    {
        Writer.WriteStartObject("capabilities");
        Writer.WriteStartArray("protocol");
        Writer.WriteStringValue("rureal-ir-v2");
        Writer.WriteEndArray();
        Writer.WriteNumber("maxContainerDepth", ReflectionSpecs.MaxContainerDepth);
        Writer.WriteStartObject("types");
        foreach ((string Path, ExportNominalKind Kind) in Context.DefinedTypes.OrderBy(Item => Item.Key, StringComparer.Ordinal))
        {
            Writer.WritePropertyName(Path);
            WriteTypeCapabilities(Writer, Kind);
        }
        Writer.WriteEndObject();
        Writer.WriteEndObject();
    }

    private static void WriteTypeCapabilities(Utf8JsonWriter Writer, ExportNominalKind Kind)
    {
        Writer.WriteStartObject();
        Writer.WriteBoolean("hashable", Kind is ExportNominalKind.Class or ExportNominalKind.Struct or ExportNominalKind.Enum or ExportNominalKind.Builtin);
        Writer.WriteBoolean("valueParam", true);
        Writer.WriteBoolean("outParam", true);
        Writer.WriteBoolean("constRefParam", true);
        Writer.WriteBoolean("returnValue", true);
        Writer.WriteEndObject();
    }

    private static void WriteExternalType(Utf8JsonWriter Writer, ExternalTypeRecord External)
    {
        Writer.WriteStartObject();
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, new TypeKeyRecord(External.Path, External.ShortName));
        Writer.WriteString("kind", NominalKindName(External.Kind));
        Writer.WriteString("origin", "EngineNotExported");
        Writer.WriteString("reason", "referenced by this module but exported by another shard or not mirrored");
        Writer.WritePropertyName("capabilities");
        WriteTypeCapabilities(Writer, External.Kind);
        Writer.WriteEndObject();
    }

    private static void WriteDiagnostic(Utf8JsonWriter Writer, ExportDiagnosticRecord Diagnostic)
    {
        Writer.WriteStartObject();
        Writer.WriteString("code", Diagnostic.Code);
        Writer.WriteString("severity", "Warning");
        Writer.WriteString("message", Diagnostic.Message);
        if (Diagnostic.TypeKey is { } TypeKey)
        {
            Writer.WritePropertyName("typeKey");
            WriteTypeKey(Writer, TypeKey);
        }
        if (!string.IsNullOrEmpty(Diagnostic.Member))
        {
            Writer.WriteString("member", Diagnostic.Member);
        }
        Writer.WriteEndObject();
    }

    private static string NominalKindName(ExportNominalKind Kind) => Kind switch
    {
        ExportNominalKind.Class => "Class",
        ExportNominalKind.Interface => "Interface",
        ExportNominalKind.Struct => "Struct",
        ExportNominalKind.Enum => "Enum",
        ExportNominalKind.Delegate => "Delegate",
        _ => "Builtin",
    };

    private static void WriteTypeKey(Utf8JsonWriter Writer, TypeKeyRecord Key)
    {
        Writer.WriteStartObject();
        Writer.WriteString("path", Key.Path);
        Writer.WriteString("shortName", Key.ShortName);
        Writer.WriteEndObject();
    }

    private static TypeKeyRecord MakeTypeKey(UhtType Type)
    {
        string Path = GetPath(Type);
        return new TypeKeyRecord(Path, GetShortName(Path));
    }

    private static string GetShortName(string Path)
    {
        int Separator = Path.LastIndexOf('.');
        return Separator >= 0 ? Path[(Separator + 1)..] : Path;
    }

    private static void WriteClass(Utf8JsonWriter Writer, UhtClass Class, ExportContext Context)
    {
        TypeKeyRecord Key = MakeTypeKey(Class);
        bool InterfaceClass = IsInterface(Class);

        Writer.WriteStartObject();
        Writer.WriteString("kind", InterfaceClass ? "Interface" : "Class");
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, Key);
        Writer.WriteString("sourceName", Class.SourceName);

        if (InterfaceClass)
        {
            Writer.WriteStartArray("functions");
            foreach (UhtFunction Function in Class.Functions
                         .Where(IsExportedFunction)
                         .OrderBy(Item => Item.SourceName, StringComparer.Ordinal))
            {
                WriteFunction(Writer, Function, Key, Context);
            }
            Writer.WriteEndArray();
            WriteMetadata(Writer, Class.MetaData);
            Writer.WriteEndObject();
            return;
        }

        if (Class.Super != null)
        {
            Context.RecordReference(Class.Super, ExportNominalKind.Class);
            Writer.WritePropertyName("super");
            WriteTypeKey(Writer, MakeTypeKey(Class.Super));
        }

        Writer.WriteStartArray("interfaces");
        HashSet<string> Interfaces = new(StringComparer.OrdinalIgnoreCase);
        foreach (UhtStruct Base in Class.Bases)
        {
            if (Base is not UhtClass BaseClass || BaseClass == Class.Super || !IsInterface(BaseClass))
            {
                continue;
            }
            string Path = GetPath(BaseClass);
            if (Interfaces.Add(Path))
            {
                Context.RecordReference(BaseClass, ExportNominalKind.Interface);
                WriteTypeKey(Writer, MakeTypeKey(BaseClass));
            }
        }
        Writer.WriteEndArray();

        Writer.WriteStartArray("properties");
        foreach (UhtProperty Property in Class.Properties
                     .Where(Item => !string.IsNullOrEmpty(Item.SourceName))
                     .OrderBy(Item => Item.SourceName, StringComparer.Ordinal))
        {
            WriteProperty(Writer, Property, Key, Context);
        }
        Writer.WriteEndArray();

        Writer.WriteStartArray("functions");
        foreach (UhtFunction Function in Class.Functions
                     .Where(IsExportedFunction)
                     .OrderBy(Item => Item.SourceName, StringComparer.Ordinal))
        {
            WriteFunction(Writer, Function, Key, Context);
        }
        Writer.WriteEndArray();

        WriteMetadata(Writer, Class.MetaData);
        Writer.WriteEndObject();
    }

    /// <summary>
    /// 委托签名函数不是可调用方法；它们只作为委托属性的签名出现。
    /// </summary>
    private static bool IsExportedFunction(UhtFunction Function)
    {
        if (Function.FunctionType != UhtFunctionType.Function)
        {
            return false;
        }

        if (Function.FunctionFlags.HasAnyFlags(EFunctionFlags.Delegate | EFunctionFlags.MulticastDelegate))
        {
            return false;
        }

        return !string.IsNullOrEmpty(Function.SourceName);
    }

    private static void WriteFunction(
        Utf8JsonWriter Writer,
        UhtFunction Function,
        TypeKeyRecord Owner,
        ExportContext Context)
    {
        bool CustomThunk = Function.FunctionExportFlags.HasAnyFlags(UhtFunctionExportFlags.CustomThunk);
        bool Wildcard = HasMetadataKey(Function.MetaData, WildcardMetadataKeys);
        bool IsRpc = HasAnyNetworkFlag(Function.FunctionFlags);
        bool IsEvent = Function.FunctionFlags.HasAnyFlags(EFunctionFlags.BlueprintEvent | EFunctionFlags.Event);
        bool IsStatic = Function.FunctionFlags.HasAnyFlags(EFunctionFlags.Static);
        bool IsNativeFlag = Function.FunctionFlags.HasAnyFlags(EFunctionFlags.Native);

        string Kind = CustomThunk
            ? "custom_thunk"
            : Wildcard
                ? "wildcard"
                : IsRpc
                    ? "rpc"
                    : IsEvent
                        ? "blueprint_event"
                        : !IsNativeFlag && !IsStatic
                            ? "native"
                            : IsStatic
                                ? "static"
                                : "normal";
        bool IsNativeEntry = Kind == "native";
        bool Restricted = IsRestrictedFunctionSignature(Function);
        bool Callable = !IsNativeEntry && !CustomThunk && !Wildcard && !Restricted;
        string ThunkKind = CustomThunk ? "CustomThunk" : Wildcard ? "Wildcard" : "Regular";

        if (Restricted)
        {
            Context.AddDiagnostic(
                "unsupported_callable_signature",
                $"function '{Function.SourceName}' carries an unsupported parameter or return type",
                Owner,
                Function.SourceName);
        }

        Writer.WriteStartObject();
        Writer.WriteString("name", Function.SourceName);
        Writer.WriteNumber("flags", (uint)Function.FunctionFlags);

        Writer.WriteStartObject("capabilities");
        Writer.WriteBoolean("callable", Callable);
        Writer.WriteBoolean("event", IsEvent);
        Writer.WriteBoolean("rpc", IsRpc);
        Writer.WriteBoolean("frameLayoutVerified", Callable);
        Writer.WriteString("thunkKind", ThunkKind);
        Writer.WriteEndObject();

        if (Function.ReturnProperty != null)
        {
            Writer.WritePropertyName("return");
            WriteReturnParam(Writer, Function.ReturnProperty, Context);
        }

        Writer.WriteStartArray("params");
        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            WriteParam(Writer, Parameter, Context);
        }
        Writer.WriteEndArray();

        WriteMetadata(Writer, Function.MetaData);
        Writer.WriteEndObject();
    }

    private static string[] LoadParameterDirections()
    {
        const string Resource = "RurealGlue.UeParamDirections";
        using var Stream = typeof(ReflectionExporter).Assembly.GetManifestResourceStream(Resource)
            ?? throw new InvalidOperationException($"Missing embedded parameter directions '{Resource}'");
        using var Reader = new StreamReader(Stream);
        const string Prefix = "RUREAL_UE_PARAM_DIRECTION(";
        var Directions = new List<string>(8);
        while (Reader.ReadLine() is { } Line)
        {
            Line = Line.Trim();
            if (Line.Length == 0 || Line.StartsWith("//", StringComparison.Ordinal))
            {
                continue;
            }
            if (!Line.StartsWith(Prefix, StringComparison.Ordinal) || !Line.EndsWith(')'))
            {
                throw new InvalidDataException($"Invalid parameter direction row '{Line}'");
            }
            string[] Fields = Line[Prefix.Length..^1].Split(',', StringSplitOptions.TrimEntries);
            if (Fields.Length != 2 || !int.TryParse(Fields[0], out int Index) || Index != Directions.Count ||
                Fields[1] is not ("in" or "out" or "inout" or "const_ref"))
            {
                throw new InvalidDataException($"Invalid parameter direction row '{Line}'");
            }
            Directions.Add(Fields[1]);
        }
        if (Directions.Count != 8)
        {
            throw new InvalidDataException($"Invalid embedded parameter directions '{Resource}'");
        }
        return Directions.ToArray();
    }

    private static void WriteParam(Utf8JsonWriter Writer, UhtProperty Parameter, ExportContext Context)
    {
        bool IsOut = Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.OutParm);
        bool IsRef = Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReferenceParm);
        bool IsConst = Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ConstParm);
        int DirectionIndex = (IsOut ? 1 : 0) | (IsRef ? 2 : 0) | (IsConst ? 4 : 0);

        Writer.WriteStartObject();
        Writer.WriteString("name", Parameter.SourceName);
        Writer.WritePropertyName("type");
        WriteType(Writer, Parameter, Context);
        Writer.WriteString("direction", ParameterDirections[DirectionIndex]);
        WriteMetadata(Writer, Parameter.MetaData);
        Writer.WriteEndObject();
    }

    private static void WriteReturnParam(Utf8JsonWriter Writer, UhtProperty Parameter, ExportContext Context)
    {
        Writer.WriteStartObject();
        Writer.WriteString("name", string.IsNullOrEmpty(Parameter.SourceName) ? "ReturnValue" : Parameter.SourceName);
        Writer.WritePropertyName("type");
        WriteType(Writer, Parameter, Context);
        Writer.WriteString("direction", "out");
        WriteMetadata(Writer, Parameter.MetaData);
        Writer.WriteEndObject();
    }

    private static bool IsRestrictedFunctionSignature(UhtFunction Function)
    {
        if (Function.ReturnProperty != null
            && (TypeContainsUnsupported(Function.ReturnProperty) || TypeContainsFieldPath(Function.ReturnProperty)))
        {
            return true;
        }
        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            if (TypeContainsUnsupported(Parameter) || TypeContainsFieldPath(Parameter))
            {
                return true;
            }
        }
        return false;
    }

    private static void WriteProperty(
        Utf8JsonWriter Writer,
        UhtProperty Property,
        TypeKeyRecord Owner,
        ExportContext Context)
    {
        bool ReadOnly = Property.PropertyFlags.HasAllFlags(EPropertyFlags.BlueprintVisible | EPropertyFlags.BlueprintReadOnly);
        bool Unsupported = TypeContainsUnsupported(Property);
        bool ReplacementUnsupported = TypeMapping.IsPropertyReplacementUnsupported(Property);
        bool Hashable = !Unsupported && IsPropertyTypeHashable(Property);

        if (Unsupported)
        {
            Context.AddDiagnostic(
                "unsupported_member_shape",
                $"property '{Property.SourceName}' has an unsupported shape and is isolated",
                Owner,
                Property.SourceName);
        }

        Writer.WriteStartObject();
        Writer.WriteString("name", Property.SourceName);
        Writer.WriteNumber("flags", MapPropertyFlags(Property));
        Writer.WriteBoolean("readOnly", ReadOnly);

        string Getter = Property.MetaData.GetValueOrDefault("BlueprintGetter");
        if (!string.IsNullOrEmpty(Getter))
        {
            Writer.WriteString("getter", Getter);
        }
        string Setter = Property.MetaData.GetValueOrDefault("BlueprintSetter");
        if (!string.IsNullOrEmpty(Setter))
        {
            Writer.WriteString("setter", Setter);
        }

        Writer.WritePropertyName("type");
        WriteType(Writer, Property, Context);

        Writer.WriteStartObject("capabilities");
        Writer.WriteBoolean("readable", !Unsupported);
        Writer.WriteBoolean("writable", !Unsupported && !ReadOnly);
        Writer.WriteBoolean("replaceable", !Unsupported && !ReadOnly && !ReplacementUnsupported);
        Writer.WriteBoolean("hashable", Hashable);
        Writer.WriteBoolean("frameSlot", !Unsupported);
        Writer.WriteBoolean("containerElement", !Unsupported);
        Writer.WriteEndObject();

        if (TryGetDelegateSignature(Property, out UhtFunction? Signature) && Signature != null)
        {
            Writer.WritePropertyName("delegateSignature");
            WriteDelegateSignature(Writer, Signature, Context);
        }

        WriteMetadata(Writer, Property.MetaData);
        Writer.WriteEndObject();
    }

    private static uint MapPropertyFlags(UhtProperty Property)
    {
        uint Flags = 0;
        EPropertyFlags Native = Property.PropertyFlags;

        if (Native.HasAnyFlags(EPropertyFlags.Edit))
        {
            Flags |= PropertyEdit;
        }
        if (Native.HasAnyFlags(EPropertyFlags.BlueprintVisible))
        {
            Flags |= PropertyBlueprintVisible;
        }
        if (Native.HasAnyFlags(EPropertyFlags.BlueprintReadOnly))
        {
            Flags |= PropertyBlueprintReadOnly;
        }
        if (Native.HasAnyFlags(EPropertyFlags.BlueprintAssignable))
        {
            Flags |= PropertyBlueprintAssignable;
        }
        if (Native.HasAnyFlags(EPropertyFlags.Net))
        {
            Flags |= PropertyReplicated;
        }
        if (Native.HasAnyFlags(EPropertyFlags.AdvancedDisplay))
        {
            Flags |= PropertyAdvancedDisplay;
        }
        if (Native.HasAnyFlags(EPropertyFlags.ExposeOnSpawn))
        {
            Flags |= PropertyExposeOnSpawn;
        }
        if (Native.HasAnyFlags(EPropertyFlags.SaveGame))
        {
            Flags |= PropertySaveGame;
        }
        if (Native.HasAnyFlags(EPropertyFlags.Transient))
        {
            Flags |= PropertyTransient;
        }
        if (Native.HasAnyFlags(EPropertyFlags.DuplicateTransient))
        {
            Flags |= PropertyDuplicateTransient;
        }
        if (Native.HasAnyFlags(EPropertyFlags.NoClear))
        {
            Flags |= PropertyNoClear;
        }
        if (Native.HasAnyFlags(EPropertyFlags.Config))
        {
            Flags |= PropertyConfig;
        }
        if (Native.HasAnyFlags(EPropertyFlags.InstancedReference))
        {
            Flags |= PropertyInstanced;
        }
        if (Native.HasAnyFlags(EPropertyFlags.ExportObject))
        {
            Flags |= PropertyExport;
        }
        if (Native.HasAnyFlags(EPropertyFlags.EditFixedSize))
        {
            Flags |= PropertyEditFixedSize;
        }
        if (Native.HasAnyFlags(EPropertyFlags.EditConst))
        {
            Flags |= PropertyEditConst;
        }
        if (Native.HasAnyFlags(EPropertyFlags.AssetRegistrySearchable))
        {
            Flags |= PropertyAssetRegistrySearchable;
        }
        if (Property.MetaData.ContainsKey("FieldNotify"))
        {
            Flags |= PropertyFieldNotify;
        }
        if (Property.MetaData.ContainsKey("BlueprintInternalUseOnly"))
        {
            Flags |= PropertyBlueprintInternalUseOnly;
        }

        return Flags;
    }

    private static bool TryGetDelegateSignature(UhtProperty Property, out UhtFunction? Signature)
    {
        switch (Property)
        {
            case UhtDelegateProperty Single:
                Signature = Single.Function;
                return Signature != null;
            case UhtMulticastDelegateProperty Multicast:
                Signature = Multicast.Function;
                return Signature != null;
            default:
                Signature = null;
                return false;
        }
    }

    private static void WriteDelegateSignature(Utf8JsonWriter Writer, UhtFunction Function, ExportContext Context)
    {
        Writer.WriteStartObject();
        Writer.WriteStartArray("params");
        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            WriteParam(Writer, Parameter, Context);
        }
        Writer.WriteEndArray();
        if (Function.ReturnProperty != null)
        {
            Writer.WritePropertyName("return");
            WriteType(Writer, Function.ReturnProperty, Context);
        }
        Writer.WriteEndObject();
    }

    private static void WriteStruct(Utf8JsonWriter Writer, UhtScriptStruct Struct, ExportContext Context)
    {
        TypeKeyRecord Key = MakeTypeKey(Struct);
        List<UhtProperty> Fields = [];
        CollectStructFields(Struct, Fields);

        if (!TryComputeMirrorLayout(Struct, out MirrorLayout Layout))
        {
            throw new InvalidOperationException(
                $"RurealGlue: unable to compute mirror layout for '{Struct.SourceName}'.");
        }

        Writer.WriteStartObject();
        Writer.WriteString("kind", "Struct");
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, Key);
        Writer.WriteString("sourceName", Struct.SourceName);
        if (MirroredStructAlignments.TryGetValue(Struct.SourceName, out uint Alignment))
        {
            Writer.WriteNumber("alignment", Alignment);
        }

        Writer.WriteStartArray("fields");
        foreach (UhtProperty Property in Fields.Where(Item => !string.IsNullOrEmpty(Item.SourceName)))
        {
            Writer.WriteStartObject();
            Writer.WriteString("name", Property.SourceName);
            Writer.WritePropertyName("type");
            WriteType(Writer, Property, Context);
            if (Property.PropertyFlags.HasAnyFlags(EPropertyFlags.BlueprintReadOnly))
            {
                Writer.WriteBoolean("readOnly", true);
            }
            else if (TypeMapping.IsPropertyReplacementUnsupported(Property))
            {
                Writer.WriteBoolean("propertyReplacementUnsupported", true);
            }
            WriteMetadata(Writer, Property.MetaData);
            Writer.WriteEndObject();
        }
        Writer.WriteEndArray();

        Writer.WritePropertyName("layout");
        WriteLayoutProof(Writer, Layout);
        WriteMetadata(Writer, Struct.MetaData);
        Writer.WriteEndObject();
    }

    private static void CollectStructFields(UhtScriptStruct Struct, List<UhtProperty> Fields)
    {
        if (Struct.Super is UhtScriptStruct BaseStruct)
        {
            CollectStructFields(BaseStruct, Fields);
        }

        Fields.AddRange(Struct.Properties);
    }

    private static void WriteEnum(Utf8JsonWriter Writer, UhtEnum Enum)
    {
        string Underlying = TypeMapping.EnumUnderlyingName(Enum);
        bool IsUnsigned = Underlying is "UInt8" or "UInt16" or "UInt32" or "UInt64";
        TypeKeyRecord Key = MakeTypeKey(Enum);

        Writer.WriteStartObject();
        Writer.WriteString("kind", "Enum");
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, Key);
        Writer.WriteString("sourceName", Enum.SourceName);
        Writer.WriteString("underlying", Underlying);
        Writer.WriteBoolean("flags", TypeMapping.EnumIsFlags(Enum));

        Writer.WriteStartArray("variants");
        // 解析状态对整枚举一致，逐项重复计算只会让 O(n) 变成 O(n²)。
        bool HasParsedValues = TryHasParsedEnumValues(Enum);
        for (int Index = 0; Index < Enum.EnumValues.Count; ++Index)
        {
            UhtEnumValue Value = Enum.EnumValues[Index];
            // 未解析的自动最大项没有可验证数值；无符号枚举不能记录 -1 占位。
            if (string.IsNullOrEmpty(Value.Name)
                || (Value.Name == Enum.GeneratedMaxName && Enum.GeneratedMaxValue == null)
                || (Value.Value < 0 && IsUnsigned)
                || (Value.Value == -1 && !HasParsedValues))
            {
                continue;
            }

            Writer.WriteStartObject();
            Writer.WriteString("name", Value.Name);
            Writer.WriteNumber("value", Value.Value);
            WriteMetadata(Writer, Enum.MetaData, Index);
            Writer.WriteEndObject();
        }
        Writer.WriteEndArray();

        WriteMetadata(Writer, Enum.MetaData);
        Writer.WriteEndObject();
    }

    private static bool TryHasParsedEnumValues(UhtEnum Enum)
        => Enum.GeneratedMaxValue != null && Enum.EnumValues.Any(Value =>
            !string.IsNullOrEmpty(Value.Name) && (Value.Value != -1 || Value.Name == Enum.GeneratedMaxName));

    private static void WriteType(Utf8JsonWriter Writer, UhtProperty Property, ExportContext Context)
    {
        Writer.WriteStartObject();
        Writer.WritePropertyName("shape");
        WriteShape(Writer, Property, Context);
        Writer.WriteEndObject();
    }

    private static void WriteShape(Utf8JsonWriter Writer, UhtProperty Property, ExportContext Context)
    {
        if (!string.IsNullOrEmpty(Property.ArrayDimensions))
        {
            WriteUnsupportedShape(Writer, "fixed_array", "fixed-size arrays are not represented as a single reflected element type");
            return;
        }

        switch (Property)
        {
            case UhtOptionalProperty Optional:
                WriteShapeHeader(Writer, "Optional");
                Writer.WritePropertyName("inner");
                WriteType(Writer, Optional.ValueProperty, Context);
                Writer.WriteEndObject();
                return;
            case UhtArrayProperty Array:
                WriteShapeHeader(Writer, "Array");
                Writer.WritePropertyName("element");
                WriteType(Writer, Array.ValueProperty, Context);
                Writer.WriteEndObject();
                return;
            case UhtSetProperty Set:
                WriteShapeHeader(Writer, "Set");
                Writer.WritePropertyName("element");
                WriteType(Writer, Set.ValueProperty, Context);
                Writer.WriteEndObject();
                return;
            case UhtMapProperty Map:
                WriteShapeHeader(Writer, "Map");
                Writer.WritePropertyName("key");
                WriteType(Writer, Map.KeyProperty, Context);
                Writer.WritePropertyName("value");
                WriteType(Writer, Map.ValueProperty, Context);
                Writer.WriteEndObject();
                return;
            case UhtDelegateProperty:
                WriteDelegateShape(Writer, "Single");
                return;
            case UhtMulticastSparseDelegateProperty:
                WriteDelegateShape(Writer, "Sparse");
                return;
            case UhtMulticastDelegateProperty:
                WriteDelegateShape(Writer, "Multicast");
                return;
        }

        var (TypeClass, Named) = TypeMapping.Classify(Property);
        if (TypeClass == null)
        {
            WriteUnsupportedShape(
                Writer,
                "unsupported_property",
                $"property type '{Property.EngineClassName}' has no IR v2 shape");
            return;
        }

        switch (TypeClass)
        {
            case "Double":
            case "Float":
            case "Bool":
            case "UInt8":
            case "Int32":
            case "UInt32":
            case "Int64":
            case "UInt64":
            case "Int16":
            case "UInt16":
            case "Int8":
                WriteScalarShape(Writer, TypeClass);
                return;
            case "String":
                WriteStringShape(Writer, Property is UhtAnsiStrProperty ? "Ansi" : "FString");
                return;
            case "Name":
                WriteStringShape(Writer, "Name");
                return;
            case "Text":
                WriteStringShape(Writer, "Text");
                return;
            case "Utf8String":
                WriteStringShape(Writer, "Utf8String");
                return;
            case "FieldPath":
                WriteShapeHeader(Writer, "FieldPath");
                Writer.WriteEndObject();
                return;
            case "Struct":
                WriteStructShape(Writer, Named, Context);
                return;
            case "Enum":
                WriteEnumShape(Writer, Named, Context);
                return;
            case "Object":
            case "Class":
            case "Interface":
            case "WeakObject":
            case "LazyObject":
            case "SoftObject":
            case "SoftClass":
                WriteObjectShape(Writer, TypeClass, Named, Context);
                return;
            default:
                WriteUnsupportedShape(
                    Writer,
                    "unsupported_property",
                    $"property type '{Property.EngineClassName}' has no IR v2 shape");
                return;
        }
    }

    private static void WriteStructShape(Utf8JsonWriter Writer, UhtType? Named, ExportContext Context)
    {
        if (Named is not UhtScriptStruct Struct)
        {
            WriteUnsupportedShape(Writer, "unsupported_struct", "struct property has no resolvable script struct");
            return;
        }
        Context.RecordReference(Struct, ExportNominalKind.Struct);
        WriteShapeHeader(Writer, "Struct");
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, MakeTypeKey(Struct));
        if (IsMirrorableStruct(Struct) && TryComputeMirrorLayout(Struct, out MirrorLayout Layout))
        {
            Writer.WritePropertyName("layout");
            WriteLayoutProof(Writer, Layout);
        }
        Writer.WriteEndObject();
    }

    private static void WriteEnumShape(Utf8JsonWriter Writer, UhtType? Named, ExportContext Context)
    {
        if (Named is not UhtEnum Enum)
        {
            WriteUnsupportedShape(Writer, "unsupported_enum", "enum property has no resolvable enum type");
            return;
        }
        Context.RecordReference(Enum, ExportNominalKind.Enum);
        WriteShapeHeader(Writer, "Enum");
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, MakeTypeKey(Enum));
        Writer.WriteString("underlying", TypeMapping.EnumUnderlyingName(Enum));
        Writer.WriteBoolean("flags", TypeMapping.EnumIsFlags(Enum));
        Writer.WriteEndObject();
    }

    private static void WriteObjectShape(
        Utf8JsonWriter Writer,
        string TypeClass,
        UhtType? Named,
        ExportContext Context)
    {
        string Reference = TypeClass switch
        {
            "Class" => "Class",
            "Interface" => "Interface",
            "WeakObject" => "Weak",
            "LazyObject" => "Lazy",
            "SoftObject" => "SoftObject",
            "SoftClass" => "SoftClass",
            _ => "Object",
        };
        if (Named != null)
        {
            Context.RecordReference(Named, ExportNominalKind.Class);
        }
        WriteShapeHeader(Writer, "Object");
        if (Named != null)
        {
            Writer.WritePropertyName("class");
            WriteTypeKey(Writer, MakeTypeKey(Named));
        }
        Writer.WriteString("reference", Reference);
        Writer.WriteEndObject();
    }

    private static void WriteScalarShape(Utf8JsonWriter Writer, string Scalar)
    {
        WriteShapeHeader(Writer, "Scalar");
        Writer.WriteString("scalar", Scalar);
        Writer.WriteEndObject();
    }

    private static void WriteStringShape(Utf8JsonWriter Writer, string Encoding)
    {
        WriteShapeHeader(Writer, "String");
        Writer.WriteString("encoding", Encoding);
        Writer.WriteEndObject();
    }

    private static void WriteDelegateShape(Utf8JsonWriter Writer, string DelegateKind)
    {
        WriteShapeHeader(Writer, "Delegate");
        Writer.WriteString("delegateKind", DelegateKind);
        Writer.WriteEndObject();
    }

    private static void WriteShapeHeader(Utf8JsonWriter Writer, string Kind)
    {
        Writer.WriteStartObject();
        Writer.WriteString("kind", Kind);
    }

    private static void WriteUnsupportedShape(Utf8JsonWriter Writer, string Code, string Reason)
    {
        WriteShapeHeader(Writer, "Unsupported");
        Writer.WriteString("code", Code);
        Writer.WriteString("reason", Reason);
        Writer.WriteEndObject();
    }

    private static void WriteLayoutProof(Utf8JsonWriter Writer, MirrorLayout Layout)
    {
        Writer.WriteStartObject();
        Writer.WriteNumber("size", Layout.Size);
        Writer.WriteNumber("align", Layout.Align);
        Writer.WriteBoolean("mirrorable", true);
        Writer.WriteStartArray("fieldOffsets");
        foreach (FieldOffsetRecord Field in Layout.Fields)
        {
            Writer.WriteStartObject();
            Writer.WriteString("name", Field.Name);
            Writer.WriteNumber("offset", Field.Offset);
            Writer.WriteNumber("size", Field.Size);
            Writer.WriteEndObject();
        }
        Writer.WriteEndArray();
        Writer.WriteEndObject();
    }

    private static bool TryComputeMirrorLayout(UhtScriptStruct Struct, out MirrorLayout Layout)
        => TryComputeMirrorLayout(Struct, new HashSet<UhtScriptStruct>(ReferenceEqualityComparer.Instance), out Layout);

    private static bool TryComputeMirrorLayout(
        UhtScriptStruct Struct,
        HashSet<UhtScriptStruct> Active,
        out MirrorLayout Layout)
    {
        Layout = new MirrorLayout(0, 1, []);
        if (!Active.Add(Struct))
        {
            return false;
        }
        try
        {
            if (!IsMirrorableStruct(Struct))
            {
                return false;
            }

            List<UhtProperty> Fields = [];
            CollectStructFields(Struct, Fields);
            List<FieldOffsetRecord> Offsets = [];
            uint Offset = 0;
            uint MaxAlign = 1;
            foreach (UhtProperty Field in Fields.Where(Item => !string.IsNullOrEmpty(Item.SourceName)))
            {
                if (!TryGetMirrorFieldLayout(Field, Active, out uint Size, out uint Align))
                {
                    return false;
                }
                MaxAlign = Math.Max(MaxAlign, Align);
                uint FieldOffset = AlignUp(Offset, Align);
                Offsets.Add(new FieldOffsetRecord(Field.SourceName, FieldOffset, Size));
                Offset = checked(FieldOffset + Size);
            }

            if (MirroredStructAlignments.TryGetValue(Struct.SourceName, out uint ForcedAlignment))
            {
                MaxAlign = Math.Max(MaxAlign, ForcedAlignment);
            }
            if (MaxAlign == 0 || (MaxAlign & (MaxAlign - 1)) != 0)
            {
                return false;
            }

            uint TotalSize = AlignUp(Offset, MaxAlign);
            if (TotalSize == 0)
            {
                return false;
            }

            Layout = new MirrorLayout(TotalSize, MaxAlign, Offsets);
            return true;
        }
        finally
        {
            Active.Remove(Struct);
        }
    }

    private static uint AlignUp(uint Value, uint Alignment)
        => Alignment <= 1 ? Value : (Value + Alignment - 1) / Alignment * Alignment;

    private static bool TryGetMirrorFieldLayout(
        UhtProperty Field,
        HashSet<UhtScriptStruct> Active,
        out uint Size,
        out uint Align)
    {
        Size = 0;
        Align = 0;
        if (!string.IsNullOrEmpty(Field.ArrayDimensions))
        {
            return false;
        }
        if (Field is UhtStructProperty { ScriptStruct: { } Nested })
        {
            if (!TryComputeMirrorLayout(Nested, Active, out MirrorLayout NestedLayout))
            {
                return false;
            }
            Size = NestedLayout.Size;
            Align = NestedLayout.Align;
            return true;
        }
        if (Field is UhtByteProperty { Enum: not null } ByteEnum)
        {
            return TypeMapping.TryGetEnumLayout(ByteEnum.Enum, out Size, out Align);
        }
        if (Field is UhtEnumProperty EnumProperty)
        {
            return TypeMapping.TryGetEnumLayout(EnumProperty.Enum, out Size, out Align);
        }
        var (TypeClass, _) = TypeMapping.Classify(Field);
        return TypeClass != null && TypeMapping.TryGetScalarLayout(TypeClass, out Size, out Align);
    }

    private static bool TypeContainsUnsupported(UhtProperty Property)
    {
        if (!string.IsNullOrEmpty(Property.ArrayDimensions))
        {
            return true;
        }
        switch (Property)
        {
            case UhtOptionalProperty Optional:
                return TypeContainsUnsupported(Optional.ValueProperty);
            case UhtArrayProperty Array:
                return TypeContainsUnsupported(Array.ValueProperty);
            case UhtSetProperty Set:
                return TypeContainsUnsupported(Set.ValueProperty);
            case UhtMapProperty Map:
                return TypeContainsUnsupported(Map.KeyProperty) || TypeContainsUnsupported(Map.ValueProperty);
            case UhtDelegateProperty:
            case UhtMulticastDelegateProperty:
                return false;
        }
        var (TypeClass, _) = TypeMapping.Classify(Property);
        return TypeClass == null;
    }

    private static bool TypeContainsFieldPath(UhtProperty Property)
    {
        switch (Property)
        {
            case UhtFieldPathProperty:
                return true;
            case UhtOptionalProperty Optional:
                return TypeContainsFieldPath(Optional.ValueProperty);
            case UhtArrayProperty Array:
                return TypeContainsFieldPath(Array.ValueProperty);
            case UhtSetProperty Set:
                return TypeContainsFieldPath(Set.ValueProperty);
            case UhtMapProperty Map:
                return TypeContainsFieldPath(Map.KeyProperty) || TypeContainsFieldPath(Map.ValueProperty);
            default:
                return false;
        }
    }

    private static bool IsPropertyTypeHashable(UhtProperty Property)
    {
        if (!string.IsNullOrEmpty(Property.ArrayDimensions))
        {
            return false;
        }
        switch (Property)
        {
            case UhtOptionalProperty:
            case UhtArrayProperty:
            case UhtSetProperty:
            case UhtMapProperty:
            case UhtDelegateProperty:
            case UhtMulticastDelegateProperty:
            case UhtInterfaceProperty:
                return false;
            case UhtFieldPathProperty:
            case UhtStructProperty:
            case UhtEnumProperty:
            case UhtByteProperty:
            case UhtObjectProperty:
            case UhtWeakObjectPtrProperty:
            case UhtLazyObjectPtrProperty:
            case UhtSoftObjectProperty:
                return true;
        }
        var (TypeClass, _) = TypeMapping.Classify(Property);
        return TypeClass != null && TypeClass is not ("Unsupported" or "Struct");
    }

    private static bool HasAnyNetworkFlag(EFunctionFlags Flags)
    {
        return Flags.HasAnyFlags(EFunctionFlags.Net | EFunctionFlags.NetServer
            | EFunctionFlags.NetClient | EFunctionFlags.NetMulticast);
    }

    private static string GetCallSpace(EFunctionFlags Flags)
    {
        if (Flags.HasAnyFlags(EFunctionFlags.NetServer))
        {
            return "server";
        }
        if (Flags.HasAnyFlags(EFunctionFlags.NetClient))
        {
            return "client";
        }
        if (Flags.HasAnyFlags(EFunctionFlags.NetMulticast))
        {
            return "net_multicast";
        }
        return "local";
    }

    private static bool HasMetadataKey(UhtMetaData MetaData, IReadOnlyCollection<string> Keys)
    {
        return Keys.Any(Key => MetaData.ContainsKey(Key));
    }

    private static void WriteMetadata(Utf8JsonWriter Writer, UhtMetaData MetaData, int NameIndex = UhtMetaData.IndexNone)
    {
        IReadOnlyDictionary<UhtMetaDataKey, string>? Dictionary = MetaData.Dictionary;
        if (Dictionary == null)
        {
            return;
        }

        bool Started = false;
        foreach (KeyValuePair<UhtMetaDataKey, string> Pair in Dictionary)
        {
            if (Pair.Key.Index != NameIndex
                || string.IsNullOrEmpty(Pair.Key.Name)
                || string.IsNullOrEmpty(Pair.Value))
            {
                continue;
            }
            if (!Started)
            {
                Writer.WriteStartObject("metadata");
                Started = true;
            }
            Writer.WriteString(Pair.Key.Name, Pair.Value);
        }
        if (Started)
        {
            Writer.WriteEndObject();
        }
    }

    private static string GetPath(UhtType Type)
    {
        string Name = Type switch
        {
            UhtClass Class => Class.EngineName,
            UhtScriptStruct Struct => Struct.EngineName,
            UhtEnum Enum => Enum.EngineName,
            _ => Type.SourceName,
        };
        return $"{Type.Package.SourceName}.{Name}";
    }

    private static void WriteSchemaIdentity(string FilePath, List<SchemaShardRecord> Shards)
    {
        List<SchemaShardRecord> Ordered = Shards.OrderBy(Item => Item.Name, StringComparer.Ordinal).ToList();
        StringBuilder Aggregate = new();
        foreach (SchemaShardRecord Shard in Ordered)
        {
            Aggregate.Append(Shard.Name).Append('\0').Append(Shard.Hash).Append('\n');
        }
        string Hash = Sha256Hex(Encoding.UTF8.GetBytes(Aggregate.ToString()));

        using var Stream = new MemoryStream();
        using (var Writer = new Utf8JsonWriter(Stream, new JsonWriterOptions
        {
            Indented = true,
            Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
        }))
        {
            Writer.WriteStartObject();
            Writer.WriteNumber("schemaVersion", ReflectionSpecs.SchemaVersion);
            Writer.WriteNumber("irVersion", ReflectionSpecs.IrVersion);
            Writer.WriteString("exporterVersion", ReflectionSpecs.ExporterVersion);
            Writer.WriteString("hash", Hash);
            Writer.WriteStartArray("shards");
            foreach (SchemaShardRecord Shard in Ordered)
            {
                Writer.WriteStartObject();
                Writer.WriteString("name", Shard.Name);
                Writer.WriteString("hash", Shard.Hash);
                Writer.WriteEndObject();
            }
            Writer.WriteEndArray();
            Writer.WriteEndObject();
        }

        WriteIfChanged(FilePath, Stream.ToArray());
    }

    private static string Sha256Hex(byte[] Content)
    {
        byte[] Digest = SHA256.HashData(Content);
        return "sha256:" + Convert.ToHexString(Digest).ToLowerInvariant();
    }

    private static void WriteIfChanged(string FilePath, byte[] Content)
    {
        if (File.Exists(FilePath) && File.ReadAllBytes(FilePath).AsSpan().SequenceEqual(Content))
        {
            return;
        }

        string DirectoryPath = Path.GetDirectoryName(FilePath)!;
        Directory.CreateDirectory(DirectoryPath);
        // Publish atomically so a crash or full disk cannot leave a truncated snapshot.
        string TempPath = Path.Combine(
            DirectoryPath,
            $".{Path.GetFileName(FilePath)}.{Environment.ProcessId}.{Guid.NewGuid():N}.tmp");
        try
        {
            File.WriteAllBytes(TempPath, Content);
            File.Move(TempPath, FilePath, overwrite: true);
        }
        finally
        {
            if (File.Exists(TempPath))
            {
                File.Delete(TempPath);
            }
        }
        Console.WriteLine($"[RurealGlue] wrote {FilePath}");
    }
}
