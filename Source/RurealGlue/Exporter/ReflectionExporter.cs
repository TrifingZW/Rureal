using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Threading;
using EpicGames.Core;
using EpicGames.UHT.Types;
using EpicGames.UHT.Utils;

namespace RurealGlue.Exporter;

/// <summary>
/// 遍历 UHT 会话中的全部包，为每个模块写入 Rust 绑定 JSON。
///
/// schema v2 记录完整类型路径、继承与接口、属性、枚举、委托签名、参数方向、
/// 调用类别和元数据；不可表达的成员保留原 UHT 种类并交给生成器逐成员隔离。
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

            byte[] Json = BuildModuleJson(ModuleName, Classes, Structs, Enums);
            WriteIfChanged(Path.Combine(OutputDirectory, $"{ModuleName}.rureal.json"), Json);
            WrittenModules.Add(ModuleName);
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

    private static byte[] BuildModuleJson(
        string Module,
        List<UhtClass> Classes,
        List<UhtScriptStruct> Structs,
        List<UhtEnum> Enums)
    {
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
            Writer.WriteString("module", Module);

            Writer.WriteStartArray("classes");
            foreach (UhtClass Class in Classes.OrderBy(GetPath, StringComparer.Ordinal))
            {
                WriteClass(Writer, Class);
            }
            Writer.WriteEndArray();

            Writer.WriteStartArray("structs");
            foreach (UhtScriptStruct Struct in Structs.OrderBy(GetPath, StringComparer.Ordinal))
            {
                WriteStruct(Writer, Struct);
            }
            Writer.WriteEndArray();

            Writer.WriteStartArray("enums");
            foreach (UhtEnum Enum in Enums.OrderBy(GetPath, StringComparer.Ordinal))
            {
                WriteEnum(Writer, Enum);
            }
            Writer.WriteEndArray();

            Writer.WriteEndObject();
        }

        return Stream.ToArray();
    }

    private static void WriteClass(Utf8JsonWriter Writer, UhtClass Class)
    {
        Writer.WriteStartObject();
        Writer.WriteString("name", Class.SourceName);
        Writer.WriteString("path", GetPath(Class));
        if (Class.Super != null)
        {
            Writer.WriteString("super", GetPath(Class.Super));
        }
        Writer.WriteBoolean("isInterface", IsInterface(Class));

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
                Writer.WriteStringValue(Path);
            }
        }
        Writer.WriteEndArray();

        Writer.WriteStartArray("properties");
        foreach (UhtProperty Property in Class.Properties
                     .Where(Item => !string.IsNullOrEmpty(Item.SourceName))
                     .OrderBy(Item => Item.SourceName, StringComparer.Ordinal))
        {
            WriteProperty(Writer, Property);
        }
        Writer.WriteEndArray();

        Writer.WriteStartArray("functions");
        foreach (UhtFunction Function in Class.Functions
                     .Where(IsExportedFunction)
                     .OrderBy(Item => Item.SourceName, StringComparer.Ordinal))
        {
            WriteFunction(Writer, Function);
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

    private static void WriteFunction(Utf8JsonWriter Writer, UhtFunction Function)
    {
        bool CustomThunk = Function.FunctionExportFlags.HasAnyFlags(UhtFunctionExportFlags.CustomThunk);
        bool Wildcard = HasMetadataKey(Function.MetaData, WildcardMetadataKeys);
        bool IsRpc = HasAnyNetworkFlag(Function.FunctionFlags);
        bool IsEvent = Function.FunctionFlags.HasAnyFlags(EFunctionFlags.BlueprintEvent | EFunctionFlags.Event);
        bool IsStatic = Function.FunctionFlags.HasAnyFlags(EFunctionFlags.Static);
        // 没有原生入口的函数只能经 ProcessEvent 或专用适配器调用；生成器隔离它们，
        // 不能把本地原生调用路径伪装成等价语义。
        bool IsNative = Function.FunctionFlags.HasAnyFlags(EFunctionFlags.Native);

        string Kind = CustomThunk
            ? "custom_thunk"
            : Wildcard
                ? "wildcard"
                : IsRpc
                    ? "rpc"
                    : IsEvent
                        ? "blueprint_event"
                        : !IsNative && !IsStatic
                            ? "native"
                            : IsStatic
                                ? "static"
                                : "normal";

        Writer.WriteStartObject();
        Writer.WriteString("name", Function.SourceName);
        Writer.WriteBoolean("static", IsStatic);
        Writer.WriteNumber("flags", (uint)Function.FunctionFlags);
        Writer.WriteString("kind", Kind);
        Writer.WriteString("callspace", GetCallSpace(Function.FunctionFlags));
        if (CustomThunk)
        {
            Writer.WriteBoolean("customThunk", true);
        }
        if (Wildcard)
        {
            Writer.WriteBoolean("wildcard", true);
        }

        if (Function.ReturnProperty != null)
        {
            Writer.WritePropertyName("return");
            WriteType(Writer, Function.ReturnProperty, ForCallFrame: true);
        }

        Writer.WriteStartArray("params");
        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            WriteParameter(Writer, Parameter);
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

    private static void WriteParameter(Utf8JsonWriter Writer, UhtProperty Parameter)
    {
        bool IsOut = Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.OutParm);
        bool IsRef = Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReferenceParm);
        bool IsConst = Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ConstParm);

        // The shared table uses out/ref/const as bits 0/1/2, independent of UE and ABI flag values.
        int DirectionIndex = (IsOut ? 1 : 0) | (IsRef ? 2 : 0) | (IsConst ? 4 : 0);

        Writer.WriteStartObject();
        Writer.WriteString("name", Parameter.SourceName);
        Writer.WritePropertyName("type");
        WriteType(Writer, Parameter, ForCallFrame: true);
        Writer.WriteString("direction", ParameterDirections[DirectionIndex]);
        if (IsOut)
        {
            Writer.WriteBoolean("out", true);
        }
        if (IsRef)
        {
            Writer.WriteBoolean("ref", true);
        }
        if (IsConst)
        {
            Writer.WriteBoolean("const", true);
        }
        WriteMetadata(Writer, Parameter.MetaData);
        Writer.WriteEndObject();
    }

    private static void WriteProperty(Utf8JsonWriter Writer, UhtProperty Property)
    {
        Writer.WriteStartObject();
        Writer.WriteString("name", Property.SourceName);
        Writer.WriteNumber("flags", MapPropertyFlags(Property));
        if (Property.PropertyFlags.HasAllFlags(EPropertyFlags.BlueprintVisible | EPropertyFlags.BlueprintReadOnly))
        {
            Writer.WriteBoolean("readOnly", true);
        }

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
        WriteType(Writer, Property);
        if (TypeMapping.IsPropertyReplacementUnsupported(Property))
        {
            Writer.WriteBoolean("propertyReplacementUnsupported", true);
        }

        if (TryGetDelegateSignature(Property, out UhtFunction? Signature) && Signature != null)
        {
            Writer.WritePropertyName("delegateSignature");
            WriteDelegateSignature(Writer, Signature);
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

    private static void WriteDelegateSignature(Utf8JsonWriter Writer, UhtFunction Function)
    {
        Writer.WriteStartObject();
        Writer.WriteStartArray("params");
        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (Parameter.PropertyFlags.HasAnyFlags(EPropertyFlags.ReturnParm))
            {
                continue;
            }
            WriteParameter(Writer, Parameter);
        }
        Writer.WriteEndArray();
        if (Function.ReturnProperty != null)
        {
            Writer.WritePropertyName("return");
            WriteType(Writer, Function.ReturnProperty, ForCallFrame: true);
        }
        Writer.WriteEndObject();
    }

    private static void WriteStruct(Utf8JsonWriter Writer, UhtScriptStruct Struct)
    {
        Writer.WriteStartObject();
        Writer.WriteString("name", Struct.SourceName);
        Writer.WriteString("path", GetPath(Struct));
        if (MirroredStructAlignments.TryGetValue(Struct.SourceName, out uint Alignment))
        {
            Writer.WriteNumber("alignment", Alignment);
        }

        List<UhtProperty> Fields = [];
        CollectStructFields(Struct, Fields);

        Writer.WriteStartArray("fields");
        foreach (UhtProperty Property in Fields.Where(Item => !string.IsNullOrEmpty(Item.SourceName)))
        {
            Writer.WriteStartObject();
            Writer.WriteString("name", Property.SourceName);
            Writer.WritePropertyName("type");
            WriteType(Writer, Property);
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
        string Underlying = Enum.UnderlyingType switch
        {
            UhtEnumUnderlyingType.Int8 => "int8",
            UhtEnumUnderlyingType.Uint8 => "uint8",
            UhtEnumUnderlyingType.Int16 => "int16",
            UhtEnumUnderlyingType.Uint16 => "uint16",
            UhtEnumUnderlyingType.Uint32 => "uint32",
            UhtEnumUnderlyingType.Int64 => "int64",
            UhtEnumUnderlyingType.Uint64 => "uint64",
            _ => "int32",
        };
        bool IsUnsigned = Underlying is "uint8" or "uint16" or "uint32" or "uint64";

        Writer.WriteStartObject();
        Writer.WriteString("name", Enum.SourceName);
        Writer.WriteString("path", GetPath(Enum));
        Writer.WriteString("underlying", Underlying);
        Writer.WriteBoolean("flags", Enum.EnumFlags.HasAnyFlags(EEnumFlags.Flags));

        Writer.WriteStartArray("values");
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

    private static void WriteType(
        Utf8JsonWriter Writer, UhtProperty Property, bool ForCallFrame = false, bool IsContainerElement = false)
    {
        Writer.WriteStartObject();

        // 固定数组没有可表达的逐元素类型树；交给生成器按稳定原因码隔离。
        if (!string.IsNullOrEmpty(Property.ArrayDimensions))
        {
            Writer.WriteString("kind", "fixed_array");
            Writer.WriteEndObject();
            return;
        }

        if (WriteContainerType(Writer, Property, ForCallFrame))
        {
            Writer.WriteEndObject();
            return;
        }

        if (TypeMapping.TryGetKind(Property, ForCallFrame, IsContainerElement, out string Kind, out UhtType? Named))
        {
            Writer.WriteString("kind", Kind);
            if (Named != null)
            {
                Writer.WriteString("path", GetPath(Named));
                Writer.WriteString("name", Named.SourceName);
            }
            Writer.WriteEndObject();
            return;
        }

        switch (Property)
        {
            case UhtDelegateProperty:
                Writer.WriteString("kind", "delegate");
                Writer.WriteString("delegateKind", "single");
                break;
            case UhtMulticastSparseDelegateProperty:
                Writer.WriteString("kind", "delegate");
                Writer.WriteString("delegateKind", "sparse");
                break;
            case UhtMulticastDelegateProperty:
                Writer.WriteString("kind", "delegate");
                Writer.WriteString("delegateKind", "multicast");
                break;
            default:
                Writer.WriteString("kind", Property.EngineClassName);
                break;
        }

        Writer.WriteEndObject();
    }

    private static bool WriteContainerType(Utf8JsonWriter Writer, UhtProperty Property, bool ForCallFrame)
    {
        switch (Property)
        {
            case UhtOptionalProperty Optional:
                Writer.WriteString("kind", TypeMapping.ReflectionName("Optional"));
                Writer.WritePropertyName("inner");
                WriteType(Writer, Optional.ValueProperty, ForCallFrame, IsContainerElement: true);
                return true;
            case UhtArrayProperty Array:
                Writer.WriteString("kind", TypeMapping.ReflectionName("Array"));
                Writer.WritePropertyName("inner");
                WriteType(Writer, Array.ValueProperty, ForCallFrame, IsContainerElement: true);
                return true;
            case UhtSetProperty Set:
                Writer.WriteString("kind", TypeMapping.ReflectionName("Set"));
                Writer.WritePropertyName("inner");
                WriteType(Writer, Set.ValueProperty, ForCallFrame, IsContainerElement: true);
                return true;
            case UhtMapProperty Map:
                Writer.WriteString("kind", TypeMapping.ReflectionName("Map"));
                Writer.WritePropertyName("key");
                WriteType(Writer, Map.KeyProperty, ForCallFrame, IsContainerElement: true);
                Writer.WritePropertyName("value");
                WriteType(Writer, Map.ValueProperty, ForCallFrame, IsContainerElement: true);
                return true;
            default:
                return false;
        }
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
        SortedList<UhtMetaDataKey, string>? Dictionary = MetaData.Dictionary;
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
