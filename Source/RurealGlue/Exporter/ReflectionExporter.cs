using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Encodings.Web;
using System.Text.Json;
using EpicGames.Core;
using EpicGames.UHT.Types;
using EpicGames.UHT.Utils;

namespace RurealGlue.Exporter;

/// <summary>
/// 遍历 UHT 会话中的全部包，为每个模块写入 Rust 绑定 JSON。
///
/// 类全部导出以保持继承闭包完整；函数只保留生成器可安全往返的签名；
/// 结构体只导出字段全为定长数值、可按字节镜像的类型。
/// </summary>
internal static class ReflectionExporter
{
    private static readonly HashSet<string> MirroredFieldKinds = new(StringComparer.Ordinal)
    {
        "double", "float", "bool", "uint8", "int32", "int64", "uint64", "int16", "uint16", "int8",
    };

    /// <summary>
    /// 可按字节镜像的结构体白名单。
    ///
    /// UHT 属性表不包含隐藏字段、编辑器字段与位域，因此任意数值结构体都无法
    /// 保证内存布局一致；仅镜像经过验证的定长数学与值类型。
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

    private static readonly object ExportLock = new();

    public static void Export(IUhtExportFactory Factory)
    {
        // UBT 可能在同一进程中并发运行多个 UHT 会话；序列化对共享输出的写入。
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

            if (Classes.Count == 0 && Structs.Count == 0)
            {
                continue;
            }

            byte[] Json = BuildModuleJson(ModuleName, Classes, Structs, Corpus);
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

    private sealed class ExportCorpus
    {
        public required List<UhtPackage> Packages { get; init; }
        public required List<UhtClass> Classes { get; init; }
        public required List<UhtScriptStruct> Structs { get; init; }
        public required Dictionary<string, string> ClassNames { get; init; }
        public required Dictionary<string, string> StructNames { get; init; }
        public required HashSet<string> StructNameSet { get; init; }
    }

    private static ExportCorpus Collect(IUhtExportFactory Factory)
    {
        List<UhtPackage> Packages = [];
        List<UhtClass> Classes = [];
        List<UhtScriptStruct> Structs = [];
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
                    Walk(Child, Classes, Structs, Visited);
                }
            }
        }

        Dictionary<string, int> ClassNameCounts = [];
        foreach (UhtClass Class in Classes)
        {
            ClassNameCounts[Class.SourceName] = ClassNameCounts.GetValueOrDefault(Class.SourceName) + 1;
        }

        Dictionary<string, string> ClassNames = new(StringComparer.Ordinal);
        foreach (UhtClass Class in Classes)
        {
            string Name = ClassNameCounts[Class.SourceName] > 1
                ? $"{GetModuleShortName(Class.Package)}_{Class.SourceName}"
                : Class.SourceName;
            ClassNames[GetPath(Class)] = Name;
        }

        Dictionary<string, string> StructNames = new(StringComparer.Ordinal);
        List<UhtScriptStruct> MirroredStructs = [];
        foreach (UhtScriptStruct Struct in Structs)
        {
            if (!IsMirrorableStruct(Struct))
            {
                continue;
            }

            string Path = GetPath(Struct);
            if (StructNames.ContainsKey(Path))
            {
                continue;
            }

            // 结构体名在生成的 Rust 类型中被直接引用；重名时跳过后出现的类型。
            if (StructNames.Values.Contains(Struct.SourceName, StringComparer.Ordinal))
            {
                Factory.Session.LogWarning($"RurealGlue: skip duplicate struct name {Struct.SourceName} ({Path})");
                continue;
            }

            StructNames[Path] = Struct.SourceName;
            MirroredStructs.Add(Struct);
        }

        HashSet<string> StructNameSet = new(StructNames.Values, StringComparer.Ordinal);
        return new ExportCorpus
        {
            Packages = Packages,
            Classes = Classes,
            Structs = MirroredStructs,
            ClassNames = ClassNames,
            StructNames = StructNames,
            StructNameSet = StructNameSet,
        };
    }

    private static void Walk(UhtType Type, List<UhtClass> Classes, List<UhtScriptStruct> Structs, HashSet<UhtType> Visited)
    {
        if (!Visited.Add(Type))
        {
            return;
        }

        if (Type is UhtClass Class && !IsInterface(Class))
        {
            Classes.Add(Class);
        }
        else if (Type is UhtScriptStruct Struct)
        {
            Structs.Add(Struct);
        }

        foreach (UhtType Child in Type.Children)
        {
            Walk(Child, Classes, Structs, Visited);
        }
    }

    private static bool IsInterface(UhtClass Class)
    {
        return (Class.ClassFlags & EClassFlags.Interface) != 0
            || Class.ClassType == UhtClassType.Interface;
    }

    private static string GetModuleShortName(UhtPackage Package)
    {
        string SourceName = Package.SourceName;
        int Separator = Math.Max(SourceName.LastIndexOf('/'), SourceName.LastIndexOf('.'));
        return Separator >= 0 ? SourceName[(Separator + 1)..] : SourceName;
    }

    /// <summary>仅镜像字段全为定长数值的结构体；位域布尔与引用字段会破坏布局。</summary>
    private static bool IsMirrorableStruct(UhtScriptStruct Struct)
    {
        if (!MirroredStructNames.Contains(Struct.SourceName) || !Struct.Properties.Any())
        {
            return false;
        }

        if (Struct.Super is UhtScriptStruct BaseStruct && !IsMirrorableStruct(BaseStruct))
        {
            return false;
        }

        foreach (UhtProperty Property in Struct.Properties)
        {
            if (!TypeMapping.TryGetKind(Property, out string Kind, out _)
                || !MirroredFieldKinds.Contains(Kind))
            {
                return false;
            }

            if (Kind == "bool")
            {
                return false;
            }
        }

        return true;
    }

    private static byte[] BuildModuleJson(
        string Module,
        List<UhtClass> Classes,
        List<UhtScriptStruct> Structs,
        ExportCorpus Corpus)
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
            Writer.WriteString("module", Module);

            Writer.WriteStartArray("classes");
            foreach (UhtClass Class in Classes
                         .OrderBy(Item => Corpus.ClassNames[GetPath(Item)], StringComparer.Ordinal))
            {
                WriteClass(Writer, Class, Corpus);
            }
            Writer.WriteEndArray();

            Writer.WriteStartArray("structs");
            foreach (UhtScriptStruct Struct in Structs
                         .OrderBy(Item => Corpus.StructNames[GetPath(Item)], StringComparer.Ordinal))
            {
                WriteStruct(Writer, Struct, Corpus);
            }
            Writer.WriteEndArray();

            Writer.WriteEndObject();
        }

        return Stream.ToArray();
    }

    private static void WriteClass(Utf8JsonWriter Writer, UhtClass Class, ExportCorpus Corpus)
    {
        Writer.WriteStartObject();
        Writer.WriteString("name", Corpus.ClassNames[GetPath(Class)]);
        Writer.WriteString("path", GetPath(Class));
        if (Class.Super != null)
        {
            Writer.WriteString("super", GetPath(Class.Super));
        }

        Writer.WriteStartArray("functions");
        foreach (UhtFunction Function in Class.Functions.OrderBy(Item => Item.SourceName, StringComparer.Ordinal))
        {
            if (ShouldSkipFunction(Function) || !TypeMapping.IsSupported(Function, Corpus.StructNameSet))
            {
                continue;
            }

            WriteFunction(Writer, Function);
        }
        Writer.WriteEndArray();

        Writer.WriteEndObject();
    }

    private static bool ShouldSkipFunction(UhtFunction Function)
    {
        if ((Function.FunctionExportFlags & UhtFunctionExportFlags.CustomThunk) != 0)
        {
            return true;
        }

        // 纯蓝图事件没有原生调用语义；BlueprintCallable 的事件仍可作为普通函数调用。
        if ((Function.FunctionFlags & EFunctionFlags.BlueprintEvent) != 0
            && (Function.FunctionFlags & EFunctionFlags.BlueprintCallable) == 0)
        {
            return true;
        }

        if ((Function.FunctionFlags & EFunctionFlags.Delegate) != 0)
        {
            return true;
        }

        return false;
    }

    private static void WriteFunction(Utf8JsonWriter Writer, UhtFunction Function)
    {
        Writer.WriteStartObject();
        Writer.WriteString("name", Function.SourceName);
        Writer.WriteBoolean("static", TypeMapping.HasAllFlags(Function.FunctionFlags, EFunctionFlags.Static));

        if (Function.ReturnProperty != null)
        {
            Writer.WritePropertyName("return");
            WriteType(Writer, Function.ReturnProperty);
        }

        Writer.WriteStartArray("params");
        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (TypeMapping.HasAllFlags(Parameter.PropertyFlags, EPropertyFlags.ReturnParm))
            {
                continue;
            }

            Writer.WriteStartObject();
            Writer.WriteString("name", Parameter.SourceName);
            Writer.WritePropertyName("type");
            WriteType(Writer, Parameter);
            if (TypeMapping.HasAllFlags(Parameter.PropertyFlags, EPropertyFlags.OutParm))
            {
                Writer.WriteBoolean("out", true);
            }
            if (TypeMapping.HasAllFlags(Parameter.PropertyFlags, EPropertyFlags.ConstParm))
            {
                Writer.WriteBoolean("const", true);
            }
            if (TypeMapping.HasAllFlags(Parameter.PropertyFlags, EPropertyFlags.ReferenceParm))
            {
                Writer.WriteBoolean("ref", true);
            }
            Writer.WriteEndObject();
        }
        Writer.WriteEndArray();

        Writer.WriteEndObject();
    }

    private static void WriteStruct(Utf8JsonWriter Writer, UhtScriptStruct Struct, ExportCorpus Corpus)
    {
        Writer.WriteStartObject();
        Writer.WriteString("name", Corpus.StructNames[GetPath(Struct)]);
        Writer.WriteString("path", GetPath(Struct));

        List<UhtProperty> Fields = [];
        CollectStructFields(Struct, Fields);

        Writer.WriteStartArray("fields");
        foreach (UhtProperty Property in Fields)
        {
            TypeMapping.TryGetKind(Property, out string Kind, out _);
            Writer.WriteStartObject();
            Writer.WriteString("name", Property.SourceName);
            Writer.WriteString("kind", Kind);
            Writer.WriteEndObject();
        }
        Writer.WriteEndArray();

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

    private static void WriteType(Utf8JsonWriter Writer, UhtProperty Property)
    {
        Writer.WriteStartObject();

        switch (Property)
        {
            case UhtArrayProperty Array:
                Writer.WriteString("kind", "array");
                Writer.WritePropertyName("inner");
                WriteType(Writer, Array.ValueProperty);
                Writer.WriteEndObject();
                return;
            case UhtSetProperty Set:
                Writer.WriteString("kind", "set");
                Writer.WritePropertyName("inner");
                WriteType(Writer, Set.ValueProperty);
                Writer.WriteEndObject();
                return;
            case UhtMapProperty Map:
                Writer.WriteString("kind", "map");
                Writer.WritePropertyName("key");
                WriteType(Writer, Map.KeyProperty);
                Writer.WritePropertyName("value");
                WriteType(Writer, Map.ValueProperty);
                Writer.WriteEndObject();
                return;
        }

        TypeMapping.TryGetKind(Property, out string Kind, out string? TypeName);
        Writer.WriteString("kind", Kind);
        if (TypeName != null)
        {
            Writer.WriteString("name", TypeName);
        }
        Writer.WriteEndObject();
    }

    private static string GetPath(UhtType Type)
    {
        string Name = Type switch
        {
            UhtClass Class => Class.EngineName,
            UhtScriptStruct Struct => Struct.EngineName,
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

        Directory.CreateDirectory(Path.GetDirectoryName(FilePath)!);
        File.WriteAllBytes(FilePath, Content);
        Console.WriteLine($"[RurealGlue] wrote {FilePath}");
    }
}
