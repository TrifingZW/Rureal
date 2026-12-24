using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using EpicGames.Core;
using EpicGames.UHT.Types;
using EpicGames.UHT.Utils;

namespace RurealGlue.Exporter;

/// <summary>
/// 遍历 UHT 会话中的全部包，为每个模块写入 Rureal IR v4 JSON（schema v5）。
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
        BuildRequestRecord Request = ResolveBuildRequest(Factory);
        ExportCorpus Corpus = Collect(Factory);
        Dictionary<UhtScriptStruct, StructMirrorResult> StructResults = AnalyzeStructs(Corpus);

        string ProjectDirectory = Factory.Session.ProjectDirectory!;
        string OutputDirectory = Path.Combine(ProjectDirectory, "Intermediate", "Rureal", "Reflection");
        Directory.CreateDirectory(OutputDirectory);
        string SchemaPath = Path.Combine(OutputDirectory, ReflectionSpecs.SchemaIdentityFile);
        string ModuleManifestPath = Path.Combine(OutputDirectory, "RurealModules.json");

        Dictionary<UhtPackage, string> PackageModules = new(ReferenceEqualityComparer.Instance);
        List<UhtModule> SessionModules = Factory.Session.Modules.ToList();
        foreach (UhtModule Module in SessionModules)
        {
            foreach (UhtPackage Package in Module.Packages)
            {
                PackageModules[Package] = Module.ShortName;
            }
        }
        SortedSet<string> ModuleNames = new(StringComparer.Ordinal);
        foreach (UhtModule Module in SessionModules)
        {
            ModuleNames.Add(Module.ShortName);
        }
        foreach (UhtPackage Package in Corpus.Packages)
        {
            if (!PackageModules.TryGetValue(Package, out string? ModuleName))
            {
                ModuleName = Package.Module.ShortName;
                PackageModules[Package] = ModuleName;
            }
            ModuleNames.Add(ModuleName);
        }

        Dictionary<string, ExportTypeRecord> GlobalTypes =
            BuildGlobalTypes(Corpus, PackageModules, StructResults);

        List<ModuleManifestRecord> ModuleRecords = [];
        HashSet<string> WrittenModules = new(StringComparer.Ordinal);
        List<SchemaShardRecord> WrittenShards = [];

        // 第二层：不同 UHT 进程可能写入同一输出目录；文件锁覆盖本轮导出、陈旧清理与清单发布。
        using (FileStream CrossProcessLock = AcquireCrossProcessLock(OutputDirectory))
        {
            foreach (string ModuleName in ModuleNames)
            {
                List<UhtClass> Classes = Corpus.Classes
                    .Where(Class => PackageModules.TryGetValue(Class.Package, out string? Owner) && Owner == ModuleName)
                    .ToList();
                List<UhtScriptStruct> Structs = Corpus.Structs
                    .Where(Struct => PackageModules.TryGetValue(Struct.Package, out string? Owner) && Owner == ModuleName)
                    .ToList();
                List<UhtEnum> Enums = Corpus.Enums
                    .Where(Enum => PackageModules.TryGetValue(Enum.Package, out string? Owner) && Owner == ModuleName)
                    .ToList();

                byte[] Json = BuildModuleJson(
                    Factory,
                    Request,
                    ModuleName,
                    Classes,
                    Structs,
                    Enums,
                    StructResults,
                    GlobalTypes);
                string ShardName = $"{ModuleName}.rureal.json";
                WriteIfChanged(Path.Combine(OutputDirectory, ShardName), Json);
                WrittenModules.Add(ModuleName);
                string ShardHash = Sha256Hex(Json);
                WrittenShards.Add(new SchemaShardRecord(ShardName, ShardHash));

                UhtModule? SessionModule = SessionModules.FirstOrDefault(Item => Item.ShortName == ModuleName);
                List<UhtPackage> ModulePackages = SessionModule != null
                    ? SessionModule.Packages.ToList()
                    : Corpus.Packages.Where(Item => PackageModules.TryGetValue(Item, out string? Owner) && Owner == ModuleName).ToList();
                UhtModule ModuleInfo = SessionModule
                    ?? ModulePackages.FirstOrDefault()?.Module
                    ?? throw new InvalidOperationException(
                        $"RurealGlue: module '{ModuleName}' has no UHT module metadata for the export manifest.");
                List<string> PackageNames = ModulePackages
                    .Select(Item => Item.SourceName)
                    .OrderBy(Item => Item, StringComparer.Ordinal)
                    .ToList();
                ModuleRecords.Add(new ModuleManifestRecord(
                    ModuleName,
                    ModuleInfo.Module.ModuleType.ToString(),
                    ModuleInfo.IsPartOfEngine,
                    PackageNames,
                    Classes.Count == 0 && Structs.Count == 0 && Enums.Count == 0,
                    ShardName,
                    ShardHash));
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

            WriteModuleManifest(ModuleManifestPath, Request, ModuleRecords);
            WriteSchemaIdentity(SchemaPath, Request, WrittenShards);
        }

        string PluginRoot = FindPluginRoot(Factory);
        RegisterExternalDependencies(Factory, Request, PluginRoot, ModuleManifestPath, SchemaPath);
        InvokeGenerator(Factory, Request, PluginRoot);
        VerifyGeneratedGlue(ProjectDirectory, Request);
    }

    private static void VerifyGeneratedGlue(string ProjectDirectory, BuildRequestRecord Request)
    {
        string GeneratedTarget = Path.Combine(
            ProjectDirectory,
            "Intermediate",
            "Rureal",
            "Generated",
            PathEncoding.EncodePathComponent(Request.TargetName));
        string Aggregate = Path.Combine(GeneratedTarget, "RurealGeneratedGlue.inl");
        if (!File.Exists(Aggregate))
        {
            throw new InvalidOperationException(
                $"Rureal generation tool reported success but did not produce '{Aggregate}' for target " +
                $"'{Request.TargetName}'.");
        }

        // 与 Rureal.Build.cs 的完成标记保持一致，供 UBT 规则求值阶段识别
        // “已生成后又缺失”的状态并明确失败，而不是静默编出无胶水宿主。
        string Marker = Path.Combine(GeneratedTarget, ".rureal-generated");
        string Expected = Request.TargetName + "\n";
        if (!File.Exists(Marker) || File.ReadAllText(Marker) != Expected)
        {
            File.WriteAllText(Marker, Expected);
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
        HashSet<UhtPackage> CollectedPackages = new(ReferenceEqualityComparer.Instance);

        void AddPackage(UhtPackage Package)
        {
            if (CollectedPackages.Add(Package))
            {
                Packages.Add(Package);
            }
        }

        void WalkRoot(UhtType Type)
        {
            AddPackage(Type.Package);
            Walk(Type, Classes, Structs, Enums, Visited);
        }

        foreach (UhtModule Module in Factory.Session.Modules)
        {
            foreach (UhtPackage Package in Module.Packages)
            {
                AddPackage(Package);
                foreach (UhtType Child in Package.Children)
                {
                    Walk(Child, Classes, Structs, Enums, Visited);
                }
            }
        }

        // 所有声明先完整收集，不在收集阶段应用镜资格过滤。被引用的声明若未进入
        // 模块包遍历，也加入语料使类型引用闭合；镜像资格由后续安全分析决定。
        bool Added = true;
        while (Added)
        {
            Added = false;
            int ClassCount = Classes.Count;
            for (int Index = 0; Index < ClassCount; ++Index)
            {
                UhtClass Class = Classes[Index];
                if (Class.Super != null && !Visited.Contains(Class.Super))
                {
                    WalkRoot(Class.Super);
                    Added = true;
                }
                foreach (UhtStruct Base in Class.Bases)
                {
                    if (Base is UhtClass BaseClass && !Visited.Contains(BaseClass))
                    {
                        WalkRoot(BaseClass);
                        Added = true;
                    }
                }
                foreach (UhtProperty Property in Class.Properties)
                {
                    Added |= AddPropertyReferences(Property, WalkRoot, Visited);
                }
                foreach (UhtFunction Function in Class.Functions)
                {
                    if (Function.ReturnProperty != null)
                    {
                        Added |= AddPropertyReferences(Function.ReturnProperty, WalkRoot, Visited);
                    }
                    foreach (UhtProperty Parameter in Function.Properties)
                    {
                        Added |= AddPropertyReferences(Parameter, WalkRoot, Visited);
                    }
                }
            }
            int StructCount = Structs.Count;
            for (int Index = 0; Index < StructCount; ++Index)
            {
                UhtScriptStruct Struct = Structs[Index];
                if (Struct.Super is UhtType Base && !Visited.Contains(Base))
                {
                    WalkRoot(Base);
                    Added = true;
                }
                foreach (UhtProperty Property in Struct.Properties)
                {
                    Added |= AddPropertyReferences(Property, WalkRoot, Visited);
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

    private static bool AddPropertyReferences(
        UhtProperty Property,
        Action<UhtType> WalkRoot,
        HashSet<UhtType> Visited)
    {
        bool Added = false;
        switch (Property)
        {
            case UhtOptionalProperty Optional:
                Added |= AddPropertyReferences(Optional.ValueProperty, WalkRoot, Visited);
                break;
            case UhtArrayProperty Array:
                Added |= AddPropertyReferences(Array.ValueProperty, WalkRoot, Visited);
                break;
            case UhtSetProperty Set:
                Added |= AddPropertyReferences(Set.ValueProperty, WalkRoot, Visited);
                break;
            case UhtMapProperty Map:
                Added |= AddPropertyReferences(Map.KeyProperty, WalkRoot, Visited);
                Added |= AddPropertyReferences(Map.ValueProperty, WalkRoot, Visited);
                break;
            case UhtDelegateProperty Delegate when Delegate.Function != null:
                Added |= AddFunctionReferences(Delegate.Function, WalkRoot, Visited);
                break;
            case UhtMulticastDelegateProperty Multicast when Multicast.Function != null:
                Added |= AddFunctionReferences(Multicast.Function, WalkRoot, Visited);
                break;
            default:
                var (_, Named) = TypeMapping.Classify(Property);
                if (Named != null && !Visited.Contains(Named) && HasExportableDeclaration(Named))
                {
                    WalkRoot(Named);
                    Added = true;
                }
                break;
        }
        return Added;
    }

    private static bool AddFunctionReferences(
        UhtFunction Function,
        Action<UhtType> WalkRoot,
        HashSet<UhtType> Visited)
    {
        bool Added = false;
        if (Function.ReturnProperty != null)
        {
            Added |= AddPropertyReferences(Function.ReturnProperty, WalkRoot, Visited);
        }
        foreach (UhtProperty Parameter in Function.Properties)
        {
            Added |= AddPropertyReferences(Parameter, WalkRoot, Visited);
        }
        return Added;
    }

    private static bool HasExportableDeclaration(UhtType Type)
        => Type switch
        {
            UhtClass Class => Class.ClassType is UhtClassType.Class or UhtClassType.Interface
                && !string.IsNullOrEmpty(Class.EngineName),
            UhtScriptStruct Struct => !string.IsNullOrEmpty(Struct.EngineName),
            UhtEnum Enum => !string.IsNullOrEmpty(Enum.EngineName),
            _ => false,
        };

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

        if (HasExportableDeclaration(Type))
        {
            switch (Type)
            {
                // `NativeInterface` 是 UINTERFACE 的 I 前缀影子类，不是运行时 UClass；
                // 导出它会与 `U` 类产生同一反射路径。
                case UhtClass Class:
                    Classes.Add(Class);
                    break;
                case UhtScriptStruct Struct:
                    Structs.Add(Struct);
                    break;
                case UhtEnum Enum:
                    Enums.Add(Enum);
                    break;
            }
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
    /// 安全分析阶段：对完整收集的结构体声明逐一决定镜像资格与布局证明。
    ///
    /// 现有白名单/显式夹具证据继续产生布局证明；未提供证据的新声明默认只记录
    /// 元数据并带稳定原因，禁止按值绑定。
    /// </summary>
    private static Dictionary<UhtScriptStruct, StructMirrorResult> AnalyzeStructs(ExportCorpus Corpus)
    {
        Dictionary<UhtScriptStruct, StructMirrorResult> Results =
            new(ReferenceEqualityComparer.Instance);
        HashSet<UhtScriptStruct> Active = new(ReferenceEqualityComparer.Instance);
        foreach (UhtScriptStruct Struct in Corpus.Structs)
        {
            AnalyzeStruct(Struct, Results, Active);
        }
        return Results;
    }

    private static StructMirrorResult AnalyzeStruct(
        UhtScriptStruct Struct,
        Dictionary<UhtScriptStruct, StructMirrorResult> Results,
        HashSet<UhtScriptStruct> Active)
    {
        if (Results.TryGetValue(Struct, out StructMirrorResult Existing))
        {
            return Existing;
        }
        if (!Active.Add(Struct))
        {
            // 值类型不能真正自引用；遇到环（损坏的头文件缓存）时按不可镜像处理。
            return new StructMirrorResult(
                false,
                null,
                "struct_layout_cycle",
                $"struct '{Struct.SourceName}' recursively contains itself",
                [new StructIssue("struct_layout_cycle", $"struct '{Struct.SourceName}' recursively contains itself", null)]);
        }

        try
        {
            StructMirrorResult Fail(string Code, string Reason, params StructIssue[] Issues)
            {
                StructMirrorResult Result = new(false, null, Code, Reason, Issues.ToList());
                Results[Struct] = Result;
                return Result;
            }

            if (!MirroredStructNames.Contains(Struct.SourceName))
            {
                if (!Struct.MetaData.ContainsKey(MirrorFixtureMetadataKey))
                {
                    string Reason =
                        $"struct '{Struct.SourceName}' is not in the verified mirror allowlist and declares no RurealMirrorFixture layout evidence";
                    return Fail("struct_mirror_evidence_missing", Reason,
                        new StructIssue("struct_mirror_evidence_missing", Reason, null));
                }
                if (!IsMirrorFixtureStruct(Struct))
                {
                    string Reason =
                        $"struct '{Struct.SourceName}' declares RurealMirrorFixture but does not have a base-less layout with exactly two int32 fields";
                    return Fail("struct_mirror_fixture_invalid", Reason,
                        new StructIssue("struct_mirror_fixture_invalid", Reason, null));
                }
            }

            if (!Struct.Properties.Any())
            {
                string Reason = $"struct '{Struct.SourceName}' has no declared properties to prove a layout";
                return Fail("struct_empty", Reason, new StructIssue("struct_empty", Reason, null));
            }

            if (Struct.Super != null)
            {
                if (Struct.Super is not UhtScriptStruct BaseStruct)
                {
                    string Reason =
                        $"struct '{Struct.SourceName}' derives from non-struct base '{Struct.Super.SourceName}'";
                    return Fail("struct_base_not_struct", Reason,
                        new StructIssue("struct_base_not_struct", Reason, null));
                }
                StructMirrorResult BaseResult = AnalyzeStruct(BaseStruct, Results, Active);
                if (!BaseResult.Mirrorable)
                {
                    string Reason =
                        $"struct '{Struct.SourceName}' derives from unproven struct '{BaseStruct.SourceName}' ({BaseResult.ReasonCode})";
                    return Fail("struct_base_not_mirrorable", Reason,
                        new StructIssue("struct_base_not_mirrorable", Reason, BaseStruct.SourceName));
                }
            }

            List<StructIssue> Issues = [];
            foreach (UhtProperty Property in Struct.Properties)
            {
                // 匿名字段会从 JSON 布局中消失，后续字段偏移随之错误。
                if (string.IsNullOrEmpty(Property.SourceName))
                {
                    Issues.Add(new StructIssue(
                        "unnamed_struct_field",
                        $"unnamed field on '{Struct.SourceName}' cannot be represented in layout offsets",
                        null));
                    continue;
                }
                if (!string.IsNullOrEmpty(Property.ArrayDimensions))
                {
                    Issues.Add(new StructIssue(
                        "fixed_array_field",
                        $"field '{Property.SourceName}' carries fixed array dimensions",
                        Property.SourceName));
                    continue;
                }
                bool NestedMirrorable = true;
                string? NestedCode = null;
                if (Property is UhtStructProperty { ScriptStruct: { } Nested })
                {
                    StructMirrorResult NestedResult = AnalyzeStruct(Nested, Results, Active);
                    NestedMirrorable = NestedResult.Mirrorable;
                    NestedCode = NestedResult.ReasonCode;
                }
                if (Property.IsBitfield)
                {
                    Issues.Add(new StructIssue(
                        "bitfield_field",
                        $"field '{Property.SourceName}' shares storage as a bitfield",
                        Property.SourceName));
                    continue;
                }
                if (!TypeMapping.IsMirrorField(Property, _ => NestedMirrorable))
                {
                    if (Property is UhtStructProperty { ScriptStruct: not null } && !NestedMirrorable)
                    {
                        Issues.Add(new StructIssue(
                            "nested_struct_unproven",
                            $"field '{Property.SourceName}' references unproven struct ({NestedCode ?? "unknown_reason"})",
                            Property.SourceName));
                    }
                    else
                    {
                        var (TypeClass, _) = TypeMapping.Classify(Property);
                        Issues.Add(new StructIssue(
                            "unsupported_field_shape",
                            $"field '{Property.SourceName}' has non-mirrorable shape '{TypeClass ?? Property.EngineClassName}'",
                            Property.SourceName));
                    }
                }
            }
            if (Issues.Count > 0)
            {
                StructIssue First = Issues[0];
                return Fail(First.Code, First.Message, Issues.ToArray());
            }

            List<UhtProperty> Fields = [];
            CollectStructFields(Struct, Fields);
            List<FieldOffsetRecord> Offsets = [];
            uint Offset = 0;
            uint MaxAlign = 1;
            foreach (UhtProperty Field in Fields.Where(Item => !string.IsNullOrEmpty(Item.SourceName)))
            {
                if (!TryGetMirrorFieldLayout(Field, Results, Active, out uint Size, out uint Align))
                {
                    string Reason =
                        $"field '{Field.SourceName}' on '{Struct.SourceName}' has no proven fixed layout size/alignment";
                    return Fail("mirror_field_layout_unavailable", Reason,
                        new StructIssue("mirror_field_layout_unavailable", Reason, Field.SourceName));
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
                string Reason = $"struct '{Struct.SourceName}' produced invalid natural alignment {MaxAlign}";
                return Fail("invalid_struct_alignment", Reason,
                    new StructIssue("invalid_struct_alignment", Reason, null));
            }

            uint TotalSize = AlignUp(Offset, MaxAlign);
            if (TotalSize == 0)
            {
                string Reason = $"struct '{Struct.SourceName}' has zero byte size";
                return Fail("struct_empty", Reason, new StructIssue("struct_empty", Reason, null));
            }

            StructMirrorResult Verified = new(
                true,
                new MirrorLayout(TotalSize, MaxAlign, Offsets),
                "mirror_layout_verified",
                "verified fixed byte layout proof",
                []);
            Results[Struct] = Verified;
            return Verified;
        }
        finally
        {
            Active.Remove(Struct);
        }
    }

    private readonly record struct SchemaShardRecord(string Name, string Hash);
    private readonly record struct BuildRequestRecord(
        string TargetName,
        string TargetType,
        string Configuration,
        string Platform,
        string Architecture,
        string EngineVersion,
        string RequestPath,
        string? BindingsWorkspace);
    private readonly record struct ModuleManifestRecord(
        string Name,
        string ModuleType,
        bool IsPartOfEngine,
        List<string> Packages,
        bool Empty,
        string Shard,
        string Hash);
    private readonly record struct TypeKeyRecord(string Path, string ShortName);
    private readonly record struct FieldOffsetRecord(string Name, uint Offset, uint Size);
    private readonly record struct MirrorLayout(uint Size, uint Align, List<FieldOffsetRecord> Fields);
    private readonly record struct EngineIdentityRecord(
        string Version,
        string Target,
        string TargetType,
        string Configuration,
        string Platform,
        string Architecture,
        string Module);
    private readonly record struct BindingRecord(string Status, string? ReasonCode, string? Reason)
    {
        public static BindingRecord Generated => new("Generated", null, null);
        public static BindingRecord MetadataOnly(string Code, string Reason) => new("MetadataOnly", Code, Reason);
    }
    private readonly record struct TypeCapabilityRecord(
        bool Hashable,
        bool ValueParam,
        bool OutParam,
        bool ConstRefParam,
        bool ReturnValue);
    private readonly record struct ExportTypeRecord(
        string Path,
        string ShortName,
        ExportNominalKind Kind,
        string Module,
        string Package,
        BindingRecord Binding,
        TypeCapabilityRecord Capabilities);
    private readonly record struct ExternalTypeRecord(
        string Path,
        string ShortName,
        ExportNominalKind Kind,
        string ReasonCode,
        string Reason,
        TypeCapabilityRecord Capabilities);
    private readonly record struct ExportDiagnosticRecord(
        string Code,
        string Message,
        TypeKeyRecord? TypeKey,
        string? Member);
    private readonly record struct StructIssue(string Code, string Message, string? Member);
    private sealed record StructMirrorResult(
        bool Mirrorable,
        MirrorLayout? Layout,
        string ReasonCode,
        string Reason,
        List<StructIssue> Issues);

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
            Dictionary<string, ExportTypeRecord> DefinedTypes,
            Dictionary<string, ExportTypeRecord> GlobalTypes,
            Dictionary<UhtScriptStruct, StructMirrorResult> StructResults)
        {
            this.ModuleName = ModuleName;
            this.Engine = Engine;
            this.DefinedTypes = DefinedTypes;
            this.GlobalTypes = GlobalTypes;
            this.StructResults = StructResults;
        }

        public string ModuleName { get; }
        public EngineIdentityRecord Engine { get; }
        public Dictionary<string, ExportTypeRecord> DefinedTypes { get; }
        public Dictionary<string, ExportTypeRecord> GlobalTypes { get; }
        public Dictionary<UhtScriptStruct, StructMirrorResult> StructResults { get; }
        public Dictionary<string, ExternalTypeRecord> ExternalTypes { get; } = new(StringComparer.Ordinal);
        public List<ExportDiagnosticRecord> Diagnostics { get; } = [];

        public StructMirrorResult GetStructResult(UhtScriptStruct Struct)
        {
            if (StructResults.TryGetValue(Struct, out StructMirrorResult Result))
            {
                return Result;
            }
            // 安全分析阶段必须覆盖全部已收集结构体；缺失代表导出器内部不一致。
            throw new InvalidOperationException(
                $"RurealGlue: struct '{Struct.SourceName}' was not analyzed before export.");
        }

        public bool IsStructMirrorable(UhtScriptStruct Struct) => GetStructResult(Struct).Mirrorable;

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

            bool Known = GlobalTypes.TryGetValue(Path, out ExportTypeRecord Global);
            ExportNominalKind ResolvedKind = Kind;
            string ReasonCode;
            string Reason;
            TypeCapabilityRecord Capabilities;
            if (Known)
            {
                // 外部声明的种类必须与引用形状一致（UInterface 类既可被
                // UClass 形状按 Class 引用，也可按 Interface 形状引用）。
                ResolvedKind = Kind;
                ReasonCode = "ExportedInOtherModule";
                Reason = $"declared in module '{Global.Module}' shard '{Global.Module}.rureal.json'";
                Capabilities = Global.Capabilities;
            }
            else if (!HasExportIdentity(Type))
            {
                ReasonCode = "UnnamedDeclaration";
                Reason = $"referenced '{Type.SourceName}' has no engine reflection name to export under";
                Capabilities = GetTypeCapabilities(ResolvedKind, Mirrorable: false);
            }
            else
            {
                ReasonCode = "NotInUhtSession";
                Reason = $"referenced '{Path}' was not part of this UHT export session";
                Capabilities = GetTypeCapabilities(ResolvedKind, Mirrorable: false);
            }

            if (ExternalTypes.TryGetValue(Path, out ExternalTypeRecord Existing))
            {
                ResolvedKind = MergeNominalKind(Existing.Kind, ResolvedKind);
                ExternalTypes[Path] = Existing with
                {
                    Kind = ResolvedKind,
                    Capabilities = MergeCapabilities(Existing.Capabilities, Capabilities),
                };
                return;
            }

            ExternalTypes[Path] = new ExternalTypeRecord(
                Path,
                GetShortName(Path),
                ResolvedKind,
                ReasonCode,
                Reason,
                Capabilities);
        }

        private static ExportNominalKind MergeNominalKind(ExportNominalKind Left, ExportNominalKind Right)
        {
            // 会话中同一个反射路径可能同时作为类引用与接口引用出现；
            // 保留更具体的接口类别，其余情况以 Class 作为外部引用类别。
            if (Left == ExportNominalKind.Interface || Right == ExportNominalKind.Interface)
            {
                return ExportNominalKind.Interface;
            }
            if (Left == ExportNominalKind.Class || Right == ExportNominalKind.Class)
            {
                return ExportNominalKind.Class;
            }
            return Left;
        }

        private static TypeCapabilityRecord MergeCapabilities(
            TypeCapabilityRecord Left,
            TypeCapabilityRecord Right)
            => new(
                Left.Hashable && Right.Hashable,
                Left.ValueParam && Right.ValueParam,
                Left.OutParam && Right.OutParam,
                Left.ConstRefParam && Right.ConstRefParam,
                Left.ReturnValue && Right.ReturnValue);

        public void AddDiagnostic(string Code, string Message, TypeKeyRecord? TypeKey, string? Member)
        {
            Diagnostics.Add(new ExportDiagnosticRecord(Code, Message, TypeKey, Member));
        }
    }

    private static Dictionary<string, ExportTypeRecord> BuildGlobalTypes(
        ExportCorpus Corpus,
        Dictionary<UhtPackage, string> PackageModules,
        Dictionary<UhtScriptStruct, StructMirrorResult> StructResults)
    {
        Dictionary<string, ExportTypeRecord> Catalog = new(StringComparer.Ordinal);
        string ModuleOf(UhtType Type)
            => PackageModules.TryGetValue(Type.Package, out string? Owner)
                ? Owner
                : GetModuleShortName(Type.Package);
        void Add(UhtType Type, ExportNominalKind Kind, BindingRecord Binding, bool Mirrorable)
        {
            string Path = GetPath(Type);
            ExportTypeRecord Record = new(
                Path,
                GetShortName(Path),
                Kind,
                ModuleOf(Type),
                Type.Package.SourceName,
                Binding,
                GetTypeCapabilities(Kind, Mirrorable));
            if (!Catalog.TryAdd(Path, Record))
            {
                throw new InvalidOperationException(
                    $"RurealGlue: duplicate reflection type path '{Path}' while building the export catalog.");
            }
        }

        foreach (UhtClass Class in Corpus.Classes)
        {
            ExportNominalKind Kind = IsInterface(Class) ? ExportNominalKind.Interface : ExportNominalKind.Class;
            Add(Class, Kind, BindingRecord.Generated, false);
        }
        foreach (UhtScriptStruct Struct in Corpus.Structs)
        {
            StructMirrorResult Result = StructResults[Struct];
            BindingRecord Binding = Result.Mirrorable
                ? BindingRecord.Generated
                : BindingRecord.MetadataOnly(Result.ReasonCode, Result.Reason);
            Add(Struct, ExportNominalKind.Struct, Binding, Result.Mirrorable);
        }
        foreach (UhtEnum Enum in Corpus.Enums)
        {
            Add(Enum, ExportNominalKind.Enum, BindingRecord.Generated, false);
        }
        return Catalog;
    }

    private static byte[] BuildModuleJson(
        IUhtExportFactory Factory,
        BuildRequestRecord Request,
        string Module,
        List<UhtClass> Classes,
        List<UhtScriptStruct> Structs,
        List<UhtEnum> Enums,
        Dictionary<UhtScriptStruct, StructMirrorResult> StructResults,
        Dictionary<string, ExportTypeRecord> GlobalTypes)
    {
        EngineIdentityRecord Engine = BuildEngineIdentity(Request, Module);
        Dictionary<string, ExportTypeRecord> DefinedTypes = new(StringComparer.Ordinal);
        foreach (UhtClass Class in Classes)
        {
            ExportNominalKind Kind = IsInterface(Class) ? ExportNominalKind.Interface : ExportNominalKind.Class;
            DefinedTypes[GetPath(Class)] = new ExportTypeRecord(
                GetPath(Class),
                GetShortName(GetPath(Class)),
                Kind,
                Module,
                Class.Package.SourceName,
                BindingRecord.Generated,
                GetTypeCapabilities(Kind, false));
        }
        foreach (UhtScriptStruct Struct in Structs)
        {
            StructMirrorResult Result = StructResults[Struct];
            BindingRecord Binding = Result.Mirrorable
                ? BindingRecord.Generated
                : BindingRecord.MetadataOnly(Result.ReasonCode, Result.Reason);
            DefinedTypes[GetPath(Struct)] = new ExportTypeRecord(
                GetPath(Struct),
                GetShortName(GetPath(Struct)),
                ExportNominalKind.Struct,
                Module,
                Struct.Package.SourceName,
                Binding,
                GetTypeCapabilities(ExportNominalKind.Struct, Result.Mirrorable));
        }
        foreach (UhtEnum Enum in Enums)
        {
            DefinedTypes[GetPath(Enum)] = new ExportTypeRecord(
                GetPath(Enum),
                GetShortName(GetPath(Enum)),
                ExportNominalKind.Enum,
                Module,
                Enum.Package.SourceName,
                BindingRecord.Generated,
                GetTypeCapabilities(ExportNominalKind.Enum, false));
        }

        ExportContext Context = new(Module, Engine, DefinedTypes, GlobalTypes, StructResults);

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
                TypeEntries.Add((GetPath(Captured), W => WriteEnum(W, Captured, Context)));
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

    private static EngineIdentityRecord BuildEngineIdentity(BuildRequestRecord Request, string Module)
    {
        return new EngineIdentityRecord(
            Request.EngineVersion,
            Request.TargetName,
            Request.TargetType,
            Request.Configuration,
            Request.Platform,
            Request.Architecture,
            Module);
    }

    private static BuildRequestRecord ResolveBuildRequest(IUhtExportFactory Factory)
    {
        string? ProjectDirectory = Factory.Session.ProjectDirectory;
        if (string.IsNullOrWhiteSpace(ProjectDirectory))
        {
            throw new InvalidOperationException(
                "RurealGlue requires Session.ProjectDirectory to locate the target build request");
        }

        string TargetName = Factory.Session.Manifest?.TargetName ?? string.Empty;
        if (string.IsNullOrWhiteSpace(TargetName))
        {
            throw new InvalidOperationException(
                "RurealGlue requires UHT manifest TargetName; refusing to infer target identity");
        }

        string RequestPath = Path.Combine(
            ProjectDirectory,
            "Intermediate",
            "Rureal",
            "Targets",
            PathEncoding.EncodePathComponent(TargetName),
            "BuildRequest.json");
        if (!File.Exists(RequestPath))
        {
            throw new InvalidOperationException(
                $"Missing Rureal target build request '{RequestPath}' for UHT manifest target '{TargetName}'. " +
                "Rebuild with the current Rureal.Build.cs; target identity is never inferred.");
        }

        JsonDocument Document;
        try
        {
            Document = JsonDocument.Parse(File.ReadAllText(RequestPath));
        }
        catch (JsonException Exception)
        {
            throw new InvalidOperationException(
                $"Invalid Rureal target build request '{RequestPath}': {Exception.Message}", Exception);
        }

        using (Document)
        {
            JsonElement Root = Document.RootElement;
            if (Root.ValueKind != JsonValueKind.Object)
            {
                throw new InvalidOperationException($"Rureal target build request '{RequestPath}' must be a JSON object");
            }
            string Field(string Name)
            {
                if (!Root.TryGetProperty(Name, out JsonElement Value) || Value.ValueKind != JsonValueKind.String)
                {
                    throw new InvalidOperationException(
                        $"Rureal target build request '{RequestPath}' is missing string field '{Name}'");
                }
                string Text = Value.GetString()!.Trim();
                if (string.IsNullOrEmpty(Text))
                {
                    throw new InvalidOperationException(
                        $"Rureal target build request '{RequestPath}' has an empty '{Name}' field");
                }
                return Text;
            }

            string RequestTarget = Field("targetName");
            string TargetType = Field("targetType");
            string Configuration = Field("configuration");
            string Platform = Field("platform");
            string Architecture = Field("architecture");

            if (!string.Equals(RequestTarget, TargetName, StringComparison.Ordinal))
            {
                throw new InvalidOperationException(
                    $"Rureal target build request mismatch: request has targetName '{RequestTarget}', " +
                    $"UHT manifest has '{TargetName}' ({RequestPath})");
            }
            RequireAllowed(TargetType, ["Editor", "Game", "Client", "Server", "Program"], "targetType", RequestPath);
            RequireAllowed(Configuration, ["Debug", "DebugGame", "Development", "Shipping", "Test"], "configuration", RequestPath);
            RequireAllowed(Platform, ["Win64", "Mac", "Linux", "LinuxArm64"], "platform", RequestPath);
            RequireAllowed(Architecture, ["x64", "arm64"], "architecture", RequestPath);

            bool ManifestIsGameTarget = Factory.Session.Manifest?.IsGameTarget ?? false;
            bool ExpectedIsGameTarget = !string.Equals(TargetType, "Program", StringComparison.Ordinal);
            if (ManifestIsGameTarget != ExpectedIsGameTarget)
            {
                throw new InvalidOperationException(
                    $"Rureal target identity conflict: UHT manifest IsGameTarget={ManifestIsGameTarget} " +
                    $"does not match request targetType '{TargetType}' ({RequestPath}). " +
                    "Editor/Game/Client/Server are game targets; only Program is not.");
            }

            string EngineVersion = Factory.Session.EngineVersion.ToString();
            if (string.IsNullOrWhiteSpace(EngineVersion) || EngineVersion == "0.0.0")
            {
                EngineVersion = "unknown";
            }

            string BindingsWorkspace;
            if (Root.TryGetProperty("bindingsWorkspace", out JsonElement WorkspaceValue))
            {
                if (WorkspaceValue.ValueKind != JsonValueKind.String
                    || string.IsNullOrWhiteSpace(WorkspaceValue.GetString()))
                {
                    throw new InvalidOperationException(
                        $"Rureal target build request '{RequestPath}' has an invalid 'bindingsWorkspace' field");
                }
                BindingsWorkspace = Path.GetFullPath(WorkspaceValue.GetString()!.Trim());
            }
            else
            {
                // 旧请求文件缺少字段时默认仍生成并校验目标级工作区；
                // P6 已移除旧单文件渲染路径，generate 始终写目标级工作区。
                BindingsWorkspace = Path.GetFullPath(Path.Combine(
                    ProjectDirectory, "Intermediate", "Rureal", "Bindings"));
            }

            return new BuildRequestRecord(
                RequestTarget,
                TargetType,
                Configuration,
                Platform,
                Architecture,
                EngineVersion,
                RequestPath,
                BindingsWorkspace);
        }
    }

    private static void RequireAllowed(string Value, string[] Allowed, string Field, string RequestPath)
    {
        if (!Allowed.Contains(Value, StringComparer.Ordinal))
        {
            throw new InvalidOperationException(
                $"Rureal target build request '{RequestPath}' has unsupported {Field} '{Value}'; " +
                $"expected one of {string.Join(", ", Allowed)}");
        }
    }

    private static void WriteEngineIdentity(Utf8JsonWriter Writer, EngineIdentityRecord Engine)
    {
        Writer.WriteStartObject("engine");
        Writer.WriteString("version", Engine.Version);
        Writer.WriteString("target", Engine.Target);
        Writer.WriteString("targetType", Engine.TargetType);
        Writer.WriteString("configuration", Engine.Configuration);
        Writer.WriteString("platform", Engine.Platform);
        Writer.WriteString("architecture", Engine.Architecture);
        Writer.WriteString("module", Engine.Module);
        Writer.WriteEndObject();
    }

    private static TypeCapabilityRecord GetTypeCapabilities(ExportNominalKind Kind, bool Mirrorable)
    {
        if (Kind == ExportNominalKind.Struct && !Mirrorable)
        {
            return new TypeCapabilityRecord(false, false, false, false, false);
        }
        bool Hashable = Kind is ExportNominalKind.Class or ExportNominalKind.Struct
            or ExportNominalKind.Enum or ExportNominalKind.Builtin;
        return new TypeCapabilityRecord(Hashable, true, true, true, true);
    }

    private static void WriteTypeCapabilities(Utf8JsonWriter Writer, TypeCapabilityRecord Capabilities)
    {
        Writer.WriteStartObject();
        Writer.WriteBoolean("hashable", Capabilities.Hashable);
        Writer.WriteBoolean("valueParam", Capabilities.ValueParam);
        Writer.WriteBoolean("outParam", Capabilities.OutParam);
        Writer.WriteBoolean("constRefParam", Capabilities.ConstRefParam);
        Writer.WriteBoolean("returnValue", Capabilities.ReturnValue);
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
        foreach (ExportTypeRecord Record in Context.DefinedTypes.Values.OrderBy(Item => Item.Path, StringComparer.Ordinal))
        {
            Writer.WritePropertyName(Record.Path);
            WriteTypeCapabilities(Writer, Record.Capabilities);
        }
        Writer.WriteEndObject();
        Writer.WriteEndObject();
    }

    private static void WriteExternalType(Utf8JsonWriter Writer, ExternalTypeRecord External)
    {
        Writer.WriteStartObject();
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, new TypeKeyRecord(External.Path, External.ShortName));
        Writer.WriteString("kind", NominalKindName(External.Kind));
        Writer.WriteString("origin", "EngineNotExported");
        Writer.WriteString("reasonCode", External.ReasonCode);
        Writer.WriteString("reason", External.Reason);
        Writer.WritePropertyName("capabilities");
        WriteTypeCapabilities(Writer, External.Capabilities);
        Writer.WriteEndObject();
    }

    private static void WriteBinding(Utf8JsonWriter Writer, BindingRecord Binding)
    {
        Writer.WriteStartObject("binding");
        Writer.WriteString("status", Binding.Status);
        if (!string.IsNullOrEmpty(Binding.ReasonCode))
        {
            Writer.WriteString("reasonCode", Binding.ReasonCode);
        }
        if (!string.IsNullOrEmpty(Binding.Reason))
        {
            Writer.WriteString("reason", Binding.Reason);
        }
        Writer.WriteEndObject();
    }

    private static void WriteDeclarationIdentity(
        Utf8JsonWriter Writer,
        UhtType Type,
        ExportContext Context,
        BindingRecord Binding)
    {
        Writer.WriteString("module", Context.ModuleName);
        Writer.WriteString("package", Type.Package.SourceName);
        WriteBinding(Writer, Binding);
    }

    private static bool HasExportIdentity(UhtType Type)
        => Type switch
        {
            UhtClass Class => !string.IsNullOrEmpty(Class.EngineName),
            UhtScriptStruct Struct => !string.IsNullOrEmpty(Struct.EngineName),
            UhtEnum Enum => !string.IsNullOrEmpty(Enum.EngineName),
            _ => false,
        };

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
        WriteDeclarationIdentity(Writer, Class, Context, BindingRecord.Generated);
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
        foreach (UhtProperty Property in Class.Properties.OrderBy(Item => Item.SourceName, StringComparer.Ordinal))
        {
            if (string.IsNullOrEmpty(Property.SourceName))
            {
                Context.AddDiagnostic(
                    "unnamed_property_skipped",
                    $"property on class '{Class.SourceName}' has no source name and was not emitted",
                    Key,
                    null);
                continue;
            }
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
        bool Restricted = IsRestrictedFunctionSignature(Function, Context);
        bool Callable = !IsNativeEntry && !CustomThunk && !Wildcard && !Restricted;
        string ThunkKind = CustomThunk ? "CustomThunk" : Wildcard ? "Wildcard" : "Regular";

        if (Restricted)
        {
            Context.AddDiagnostic(
                "unsupported_callable_signature",
                $"function '{Function.SourceName}' carries an unsupported parameter or return type",
                Owner,
                Function.SourceName);
            if (UnboundStructReasonInFunction(Function, Context) is { } StructReason)
            {
                Context.AddDiagnostic(
                    "unbindable_signature_type",
                    $"function '{Function.SourceName}' references {StructReason}",
                    Owner,
                    Function.SourceName);
            }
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

    private static bool IsRestrictedFunctionSignature(UhtFunction Function, ExportContext Context)
    {
        if (Function.ReturnProperty != null
            && (TypeContainsUnsupported(Function.ReturnProperty)
                || TypeContainsFieldPath(Function.ReturnProperty)
                || UnboundStructReason(Function.ReturnProperty, Context) != null))
        {
            return true;
        }
        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            if (TypeContainsUnsupported(Parameter)
                || TypeContainsFieldPath(Parameter)
                || UnboundStructReason(Parameter, Context) != null)
            {
                return true;
            }
        }
        return false;
    }

    private static string? UnboundStructReasonInFunction(UhtFunction Function, ExportContext Context)
    {
        if (Function.ReturnProperty != null && UnboundStructReason(Function.ReturnProperty, Context) is { } ReturnReason)
        {
            return ReturnReason;
        }
        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            if (UnboundStructReason(Parameter, Context) is { } ParameterReason)
            {
                return ParameterReason;
            }
        }
        return null;
    }

    private static string? UnboundStructReason(UhtProperty Property, ExportContext Context)
    {
        switch (Property)
        {
            case UhtOptionalProperty Optional:
                return UnboundStructReason(Optional.ValueProperty, Context);
            case UhtArrayProperty Array:
                return UnboundStructReason(Array.ValueProperty, Context);
            case UhtSetProperty Set:
                return UnboundStructReason(Set.ValueProperty, Context);
            case UhtMapProperty Map:
                return UnboundStructReason(Map.KeyProperty, Context)
                    ?? UnboundStructReason(Map.ValueProperty, Context);
            case UhtStructProperty { ScriptStruct: { } Nested }:
                StructMirrorResult Result = Context.GetStructResult(Nested);
                if (!Result.Mirrorable)
                {
                    return $"metadata-only struct '{Nested.SourceName}' ({Result.ReasonCode}: {Result.Reason})";
                }
                return null;
            case UhtDelegateProperty Delegate when Delegate.Function != null:
                return UnboundStructReasonInSignature(Delegate.Function, Context);
            case UhtMulticastDelegateProperty Multicast when Multicast.Function != null:
                return UnboundStructReasonInSignature(Multicast.Function, Context);
        }
        return null;
    }

    private static string? UnboundStructReasonInSignature(UhtFunction Signature, ExportContext Context)
    {
        if (Signature.ReturnProperty != null && UnboundStructReason(Signature.ReturnProperty, Context) is { } ReturnReason)
        {
            return ReturnReason;
        }
        foreach (UhtProperty Parameter in Signature.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            if (UnboundStructReason(Parameter, Context) is { } ParameterReason)
            {
                return ParameterReason;
            }
        }
        return null;
    }

    private static void WriteProperty(
        Utf8JsonWriter Writer,
        UhtProperty Property,
        TypeKeyRecord Owner,
        ExportContext Context)
    {
        bool ReadOnly = Property.PropertyFlags.HasAllFlags(EPropertyFlags.BlueprintVisible | EPropertyFlags.BlueprintReadOnly);
        string? UnboundReason = UnboundStructReason(Property, Context);
        bool Unsupported = TypeContainsUnsupported(Property) || UnboundReason != null;
        bool ReplacementUnsupported = TypeMapping.IsPropertyReplacementUnsupported(Property);
        bool Hashable = !Unsupported && IsPropertyTypeHashable(Property);

        if (TypeContainsUnsupported(Property))
        {
            Context.AddDiagnostic(
                "unsupported_member_shape",
                $"property '{Property.SourceName}' has an unsupported shape and is isolated",
                Owner,
                Property.SourceName);
        }
        else if (UnboundReason != null)
        {
            Context.AddDiagnostic(
                "unbindable_member_type",
                $"property '{Property.SourceName}' references {UnboundReason} and is isolated",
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
        StructMirrorResult Mirror = Context.GetStructResult(Struct);
        BindingRecord Binding = Mirror.Mirrorable
            ? BindingRecord.Generated
            : BindingRecord.MetadataOnly(Mirror.ReasonCode, Mirror.Reason);
        if (!Mirror.Mirrorable)
        {
            foreach (StructIssue Issue in Mirror.Issues)
            {
                Context.AddDiagnostic(Issue.Code, Issue.Message, Key, Issue.Member);
            }
        }

        Writer.WriteStartObject();
        Writer.WriteString("kind", "Struct");
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, Key);
        WriteDeclarationIdentity(Writer, Struct, Context, Binding);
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

        if (Mirror.Mirrorable && Mirror.Layout is { } Layout)
        {
            Writer.WritePropertyName("layout");
            WriteLayoutProof(Writer, Layout);
        }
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

    private static void WriteEnum(Utf8JsonWriter Writer, UhtEnum Enum, ExportContext Context)
    {
        string Underlying = TypeMapping.EnumUnderlyingName(Enum);
        bool IsUnsigned = Underlying is "UInt8" or "UInt16" or "UInt32" or "UInt64";
        TypeKeyRecord Key = MakeTypeKey(Enum);

        Writer.WriteStartObject();
        Writer.WriteString("kind", "Enum");
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, Key);
        WriteDeclarationIdentity(Writer, Enum, Context, BindingRecord.Generated);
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
                Context.AddDiagnostic(
                    "unrepresentable_enum_variant",
                    $"enum '{Enum.SourceName}' variant #{Index} has no verified name or value",
                    Key,
                    string.IsNullOrEmpty(Value.Name) ? null : Value.Name);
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
        if (Named is not UhtScriptStruct Struct || string.IsNullOrEmpty(Struct.EngineName))
        {
            WriteUnsupportedShape(Writer, "unsupported_struct", "struct property has no resolvable script struct");
            return;
        }
        Context.RecordReference(Struct, ExportNominalKind.Struct);
        WriteShapeHeader(Writer, "Struct");
        Writer.WritePropertyName("key");
        WriteTypeKey(Writer, MakeTypeKey(Struct));
        if (Context.StructResults.TryGetValue(Struct, out StructMirrorResult Mirror)
            && Mirror.Mirrorable
            && Mirror.Layout is { } Layout)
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

    private static uint AlignUp(uint Value, uint Alignment)
        => Alignment <= 1 ? Value : (Value + Alignment - 1) / Alignment * Alignment;

    private static bool TryGetMirrorFieldLayout(
        UhtProperty Field,
        Dictionary<UhtScriptStruct, StructMirrorResult> Results,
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
            StructMirrorResult NestedResult = AnalyzeStruct(Nested, Results, Active);
            if (!NestedResult.Mirrorable || NestedResult.Layout is not { } NestedLayout)
            {
                return false;
            }
            Size = NestedLayout.Size;
            Align = NestedLayout.Align;
            return true;
        }
        // ByteProperty 始终以 uint8 存储，即使枚举声明了更宽的基础类型（TEnumAsByte）。
        if (Field is UhtByteProperty)
        {
            return TypeMapping.TryGetScalarLayout("UInt8", out Size, out Align);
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
            case UhtDelegateProperty Delegate when Delegate.Function != null:
                return TypeContainsUnsupportedInSignature(Delegate.Function);
            case UhtMulticastDelegateProperty Multicast when Multicast.Function != null:
                return TypeContainsUnsupportedInSignature(Multicast.Function);
            case UhtDelegateProperty:
            case UhtMulticastDelegateProperty:
                return false;
        }
        var (TypeClass, Named) = TypeMapping.Classify(Property);
        if (TypeClass == null)
        {
            return true;
        }
        return TypeClass == "Struct" && Named is not UhtScriptStruct;
    }

    private static bool TypeContainsUnsupportedInSignature(UhtFunction Signature)
    {
        if (Signature.ReturnProperty != null && TypeContainsUnsupported(Signature.ReturnProperty))
        {
            return true;
        }
        foreach (UhtProperty Parameter in Signature.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            if (TypeContainsUnsupported(Parameter))
            {
                return true;
            }
        }
        return false;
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

    private static void WriteSchemaIdentity(
        string FilePath,
        BuildRequestRecord Request,
        List<SchemaShardRecord> Shards)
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
            WriteCorpusIdentity(Writer, Request);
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

    private static void WriteCorpusIdentity(Utf8JsonWriter Writer, BuildRequestRecord Request)
    {
        Writer.WriteStartObject("identity");
        Writer.WriteString("version", Request.EngineVersion);
        Writer.WriteString("target", Request.TargetName);
        Writer.WriteString("targetType", Request.TargetType);
        Writer.WriteString("configuration", Request.Configuration);
        Writer.WriteString("platform", Request.Platform);
        Writer.WriteString("architecture", Request.Architecture);
        Writer.WriteEndObject();
    }

    private static void WriteModuleManifest(
        string FilePath,
        BuildRequestRecord Request,
        List<ModuleManifestRecord> Modules)
    {
        List<ModuleManifestRecord> Ordered = Modules.OrderBy(Item => Item.Name, StringComparer.Ordinal).ToList();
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
            WriteCorpusIdentity(Writer, Request);
            Writer.WriteStartArray("modules");
            foreach (ModuleManifestRecord Module in Ordered)
            {
                Writer.WriteStartObject();
                Writer.WriteString("name", Module.Name);
                Writer.WriteString("moduleType", Module.ModuleType);
                Writer.WriteBoolean("isPartOfEngine", Module.IsPartOfEngine);
                Writer.WriteStartArray("packages");
                foreach (string Package in Module.Packages)
                {
                    Writer.WriteStringValue(Package);
                }
                Writer.WriteEndArray();
                Writer.WriteBoolean("empty", Module.Empty);
                Writer.WriteString("shard", Module.Shard);
                Writer.WriteString("hash", Module.Hash);
                Writer.WriteEndObject();
            }
            Writer.WriteEndArray();
            Writer.WriteEndObject();
        }
        WriteIfChanged(FilePath, Stream.ToArray());
    }

    private static void RegisterExternalDependencies(
        IUhtExportFactory Factory,
        BuildRequestRecord Request,
        string PluginRoot,
        string ModuleManifestPath,
        string SchemaPath)
    {
        AddExternalDependencyIfExists(Factory, Request.RequestPath);
        AddExternalDependencyIfExists(Factory, ModuleManifestPath);
        AddExternalDependencyIfExists(Factory, SchemaPath);

        string ProjectDirectory = Factory.Session.ProjectDirectory!;
        foreach (string Descriptor in Directory.EnumerateFiles(ProjectDirectory, "*.uproject", SearchOption.TopDirectoryOnly))
        {
            AddExternalDependencyIfExists(Factory, Descriptor);
        }
        string PluginsDirectory = Path.Combine(ProjectDirectory, "Plugins");
        if (Directory.Exists(PluginsDirectory))
        {
            foreach (string Descriptor in Directory.EnumerateFiles(PluginsDirectory, "*.uplugin", SearchOption.AllDirectories))
            {
                AddExternalDependencyIfExists(Factory, Descriptor);
            }
        }
        AddExternalDependencyIfExists(Factory, Path.Combine(PluginRoot, "Rureal.uplugin"));
        AddExternalDependencyIfExists(Factory, Path.Combine(PluginRoot, "Source", "Rureal", "Rureal.Build.cs"));

        foreach (string Relative in new[]
        {
            "Rust/Cargo.toml",
            "Rust/Cargo.lock",
            "Rust/crates/rureal-codegen/Cargo.toml",
            "Rust/crates/rureal-ir/Cargo.toml",
            "Rust/crates/rureal-sys/Cargo.toml",
            "Rust/xtask/Cargo.toml",
        })
        {
            AddExternalDependencyIfExists(Factory, Path.Combine(PluginRoot, Relative));
        }

        foreach (string RelativeDirectory in new[]
        {
            "Rust/crates/rureal-codegen/src",
            "Rust/crates/rureal-ir/src",
            "Rust/crates/rureal-sys/src",
            "Rust/crates/rureal-engine/src",
            "Rust/xtask/src",
        })
        {
            string DirectoryPath = Path.Combine(PluginRoot, RelativeDirectory);
            if (!Directory.Exists(DirectoryPath))
            {
                continue;
            }
            foreach (string File in Directory.EnumerateFiles(DirectoryPath, "*", SearchOption.AllDirectories)
                         .Where(File => File.EndsWith(".rs", StringComparison.OrdinalIgnoreCase)))
            {
                AddExternalDependencyIfExists(Factory, File);
            }
        }
        string SysDirectory = Path.Combine(PluginRoot, "Rust", "crates", "rureal-sys");
        if (Directory.Exists(SysDirectory))
        {
            foreach (string File in Directory.EnumerateFiles(SysDirectory, "*.inl", SearchOption.TopDirectoryOnly)
                         .Concat(Directory.EnumerateFiles(SysDirectory, "*.rs", SearchOption.TopDirectoryOnly)))
            {
                AddExternalDependencyIfExists(Factory, File);
            }
        }

        if (FindPrebuiltGenerator(PluginRoot) is { } Tool)
        {
            AddExternalDependencyIfExists(Factory, Tool);
        }
    }

    private static void AddExternalDependencyIfExists(IUhtExportFactory Factory, string Path)
    {
        if (!string.IsNullOrWhiteSpace(Path) && File.Exists(Path))
        {
            Factory.AddExternalDependency(Path);
        }
    }

    private static string FindPluginRoot(IUhtExportFactory Factory)
    {
        string? AssemblyDirectory = Path.GetDirectoryName(typeof(ReflectionExporter).Assembly.Location);
        foreach (string? Start in new[]
                 {
                     AssemblyDirectory,
                     Factory.Session.ProjectDirectory is { } Project
                         ? Path.Combine(Project, "Plugins", "Rureal")
                         : null,
                 })
        {
            if (string.IsNullOrWhiteSpace(Start))
            {
                continue;
            }
            string? Current = Path.GetFullPath(Start);
            while (!string.IsNullOrEmpty(Current))
            {
                if (File.Exists(Path.Combine(Current, "Rureal.uplugin")))
                {
                    return Current;
                }
                string? Parent = Path.GetDirectoryName(Current);
                if (string.IsNullOrEmpty(Parent) || string.Equals(Parent, Current, StringComparison.Ordinal))
                {
                    break;
                }
                Current = Parent;
            }
        }
        throw new InvalidOperationException(
            "RurealGlue could not locate the Rureal plugin root (Rureal.uplugin) for generator inputs");
    }

    private static string? FindPrebuiltGenerator(string PluginRoot)
    {
        string? Override = Environment.GetEnvironmentVariable("RUREAL_GENERATOR_TOOL");
        if (!string.IsNullOrWhiteSpace(Override) && File.Exists(Override))
        {
            return Override;
        }
        string Executable = OperatingSystem.IsWindows() ? "xtask.exe" : "xtask";
        List<string> Candidates = [
            Path.Combine(PluginRoot, "Rust", "target", "release", Executable),
            Path.Combine(PluginRoot, "Rust", "target", "debug", Executable),
        ];
        return Candidates.Where(File.Exists)
            .OrderByDescending(Path => File.GetLastWriteTimeUtc(Path))
            .FirstOrDefault();
    }

    private static bool GeneratorSourcesNewerThan(string PluginRoot, string Tool)
    {
        DateTime ToolTime = File.GetLastWriteTimeUtc(Tool);
        foreach (string RelativeDirectory in new[]
                 {
                     "Rust/crates/rureal-codegen/src",
                     "Rust/crates/rureal-ir/src",
                     "Rust/crates/rureal-sys/src",
                     "Rust/xtask/src",
                 })
        {
            string DirectoryPath = Path.Combine(PluginRoot, RelativeDirectory);
            if (!Directory.Exists(DirectoryPath))
            {
                continue;
            }
            if (Directory.EnumerateFiles(DirectoryPath, "*.rs", SearchOption.AllDirectories)
                .Any(SourceFile => System.IO.File.GetLastWriteTimeUtc(SourceFile) > ToolTime))
            {
                return true;
            }
        }
        string SysDirectory = Path.Combine(PluginRoot, "Rust", "crates", "rureal-sys");
        if (Directory.Exists(SysDirectory))
        {
            IEnumerable<string> SysInputs = Directory.EnumerateFiles(SysDirectory, "*.rs", SearchOption.TopDirectoryOnly)
                .Concat(Directory.EnumerateFiles(SysDirectory, "*.inl", SearchOption.TopDirectoryOnly));
            if (SysInputs.Any(InputFile => System.IO.File.GetLastWriteTimeUtc(InputFile) > ToolTime))
            {
                return true;
            }
        }
        return false;
    }

    private static void InvokeGenerator(
        IUhtExportFactory Factory,
        BuildRequestRecord Request,
        string PluginRoot)
    {
        string ProjectDirectory = Factory.Session.ProjectDirectory!;
        string? Prebuilt = FindPrebuiltGenerator(PluginRoot);
        bool UsePrebuilt = Prebuilt != null && !GeneratorSourcesNewerThan(PluginRoot, Prebuilt);

        ProcessStartInfo StartInfo = new()
        {
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            CreateNoWindow = true,
            WorkingDirectory = Path.Combine(PluginRoot, "Rust"),
        };
        if (UsePrebuilt)
        {
            StartInfo.FileName = Prebuilt!;
            StartInfo.ArgumentList.Add("generate");
            StartInfo.ArgumentList.Add("--project");
            StartInfo.ArgumentList.Add(ProjectDirectory);
            AddWorkspaceArguments(StartInfo, Request);
        }
        else
        {
            if (Prebuilt != null)
            {
                Factory.Session.LogInfo(
                    $"Rureal prebuilt generator '{Prebuilt}' is older than generator sources; building it via cargo run");
            }
            else
            {
                Factory.Session.LogInfo(
                    $"Rureal prebuilt xtask not found under {PluginRoot}/Rust/target; building it via cargo run");
            }
            StartInfo.FileName = "cargo";
            StartInfo.ArgumentList.Add("run");
            StartInfo.ArgumentList.Add("--manifest-path");
            StartInfo.ArgumentList.Add(Path.Combine(PluginRoot, "Rust", "Cargo.toml"));
            StartInfo.ArgumentList.Add("-p");
            StartInfo.ArgumentList.Add("xtask");
            StartInfo.ArgumentList.Add("--");
            StartInfo.ArgumentList.Add("generate");
            StartInfo.ArgumentList.Add("--project");
            StartInfo.ArgumentList.Add(ProjectDirectory);
            AddWorkspaceArguments(StartInfo, Request);
        }

        Factory.Session.LogInfo(
            $"RurealGlue synchronously generating bindings: {StartInfo.FileName} {string.Join(" ", StartInfo.ArgumentList)}");

        using Process ToolProcess = new();
        ToolProcess.StartInfo = StartInfo;
        try
        {
            ToolProcess.Start();
        }
        catch (Exception Exception)
        {
            throw new InvalidOperationException(
                $"Failed to start Rureal generation tool '{StartInfo.FileName}': {Exception.Message}", Exception);
        }
        Task<string> StandardOutput = ToolProcess.StandardOutput.ReadToEndAsync();
        Task<string> StandardError = ToolProcess.StandardError.ReadToEndAsync();
        ToolProcess.WaitForExit();
        string Output = StandardOutput.GetAwaiter().GetResult();
        string Error = StandardError.GetAwaiter().GetResult();
        foreach (string Line in Output.Split('\n', StringSplitOptions.RemoveEmptyEntries))
        {
            Factory.Session.LogInfo($"[RurealGlue generator] {Line.TrimEnd('\r')}");
        }
        if (!string.IsNullOrWhiteSpace(Error))
        {
            Factory.Session.LogInfo($"[RurealGlue generator stderr] {Error}");
        }
        if (ToolProcess.ExitCode != 0)
        {
            throw new InvalidOperationException(
                $"Rureal generation tool failed with exit code {ToolProcess.ExitCode} for target " +
                $"'{Request.TargetName}' ({Request.TargetType}/{Request.Configuration}/{Request.Platform}/{Request.Architecture}). " +
                $"stdout: {Tail(Output)}; stderr: {Tail(Error)}");
        }
    }

    private static void AddWorkspaceArguments(ProcessStartInfo StartInfo, BuildRequestRecord Request)
    {
        if (string.IsNullOrWhiteSpace(Request.BindingsWorkspace))
        {
            throw new InvalidOperationException(
                $"Rureal build request for '{Request.TargetName}' has no bindingsWorkspace");
        }
        StartInfo.ArgumentList.Add("--workspace");
        StartInfo.ArgumentList.Add("--output");
        StartInfo.ArgumentList.Add(Request.BindingsWorkspace);
        StartInfo.ArgumentList.Add("--target");
        StartInfo.ArgumentList.Add(Request.TargetName);
        StartInfo.ArgumentList.Add("--target-type");
        StartInfo.ArgumentList.Add(Request.TargetType);
        StartInfo.ArgumentList.Add("--configuration");
        StartInfo.ArgumentList.Add(Request.Configuration);
        StartInfo.ArgumentList.Add("--platform");
        StartInfo.ArgumentList.Add(Request.Platform);
        StartInfo.ArgumentList.Add("--architecture");
        StartInfo.ArgumentList.Add(Request.Architecture);
    }

    private static string Tail(string Text)
    {
        const int Limit = 4000;
        return Text.Length <= Limit ? Text : Text[^Limit..];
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
