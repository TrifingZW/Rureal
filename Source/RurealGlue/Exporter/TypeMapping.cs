using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using EpicGames.Core;
using EpicGames.UHT.Types;

namespace RurealGlue.Exporter;

/// <summary>Maps UHT property shapes to the shared reflection type rules.</summary>
internal static class TypeMapping
{
    private const int MaxReplacementDepth = 32;
    private static readonly CapabilityManifest Capabilities = LoadCapabilities();
    private static readonly Dictionary<string, (string ReflectionName, int Traits)> Rules = LoadRules();

    private sealed class CapabilityManifest
    {
        public Dictionary<string, int> Masks { get; } = new(StringComparer.Ordinal);
        public Dictionary<string, int> KindTraits { get; } = new(StringComparer.Ordinal);

        public int Mask(string Capability) => Masks.TryGetValue(Capability, out int Value)
            ? Value
            : throw new InvalidDataException($"Unknown type capability '{Capability}'");
    }

    private static CapabilityManifest LoadCapabilities()
    {
        const string Resource = "RurealGlue.TypeCapabilities";
        const string CapabilityPrefix = "RUREAL_TYPE_CAPABILITY(";
        const string KindPrefix = "RUREAL_TYPE_CAPABILITIES(";
        using var Stream = typeof(TypeMapping).Assembly.GetManifestResourceStream(Resource)
            ?? throw new InvalidOperationException($"Missing embedded type capabilities '{Resource}'");
        using var Reader = new StreamReader(Stream);
        var Result = new CapabilityManifest();
        var SeenBits = new Dictionary<int, string>();
        var KindCapabilities = new Dictionary<string, List<string>>(StringComparer.Ordinal);
        while (Reader.ReadLine() is { } Line)
        {
            Line = Line.Trim();
            if (Line.Length == 0 || Line.StartsWith("//", StringComparison.Ordinal))
            {
                continue;
            }
            if (Line.StartsWith(CapabilityPrefix, StringComparison.Ordinal) && Line.EndsWith(')'))
            {
                string[] Fields = Line[CapabilityPrefix.Length..^1].Split(',', StringSplitOptions.TrimEntries);
                if (Fields.Length != 3
                    || Fields[0].Length == 0
                    || !int.TryParse(Fields[1], NumberStyles.None, CultureInfo.InvariantCulture, out int Bit)
                    || Bit >= 16
                    || Fields[2].Length < 2 || Fields[2][0] != '"' || Fields[2][^1] != '"')
                {
                    throw new InvalidDataException($"Invalid type capability definition: {Line}");
                }
                if (Result.Masks.ContainsKey(Fields[0]))
                {
                    throw new InvalidDataException($"Duplicate type capability name: {Fields[0]}");
                }
                if (SeenBits.TryGetValue(Bit, out string? Other))
                {
                    throw new InvalidDataException(
                        $"Type capability bit {Bit} is shared by '{Other}' and '{Fields[0]}'");
                }
                Result.Masks.Add(Fields[0], 1 << Bit);
                SeenBits.Add(Bit, Fields[0]);
                continue;
            }
            if (Line.StartsWith(KindPrefix, StringComparison.Ordinal) && Line.EndsWith(')'))
            {
                string[] Fields = Line[KindPrefix.Length..^1].Split(',', 2, StringSplitOptions.TrimEntries);
                if (Fields.Length != 2 || Fields[0].Length == 0)
                {
                    throw new InvalidDataException($"Invalid type capability kind: {Line}");
                }
                if (KindCapabilities.ContainsKey(Fields[0]))
                {
                    throw new InvalidDataException($"Duplicate type capability kind: {Fields[0]}");
                }
                var Names = new List<string>();
                if (Fields[1] != "0")
                {
                    foreach (string Name in Fields[1].Split('|', StringSplitOptions.TrimEntries))
                    {
                        if (Name.Length == 0 || Names.Contains(Name))
                        {
                            throw new InvalidDataException($"Invalid type capability kind: {Line}");
                        }
                        Names.Add(Name);
                    }
                }
                KindCapabilities.Add(Fields[0], Names);
                continue;
            }
            throw new InvalidDataException($"Invalid type capability row: {Line}");
        }
        foreach (var (Kind, Names) in KindCapabilities)
        {
            int Traits = 0;
            foreach (string Name in Names)
            {
                if (!Result.Masks.TryGetValue(Name, out int Mask))
                {
                    throw new InvalidDataException(
                        $"Type capability kind '{Kind}' references unknown capability '{Name}'");
                }
                Traits |= Mask;
            }
            Result.KindTraits.Add(Kind, Traits);
        }
        return Result;
    }

    private static Dictionary<string, (string, int)> LoadRules()
    {
        const string Resource = "RurealGlue.ScriptTypeRules";
        const string Prefix = "RUREAL_SCRIPT_TYPE(";
        using var Stream = typeof(TypeMapping).Assembly.GetManifestResourceStream(Resource)
            ?? throw new InvalidOperationException($"Missing embedded type rules '{Resource}'");
        using var Reader = new StreamReader(Stream);
        var Result = new Dictionary<string, (string, int)>(StringComparer.Ordinal);
        while (Reader.ReadLine() is { } Line)
        {
            Line = Line.Trim();
            if (Line.Length == 0 || Line.StartsWith("//", StringComparison.Ordinal))
            {
                continue;
            }
            if (!Line.StartsWith(Prefix, StringComparison.Ordinal) || !Line.EndsWith(')'))
            {
                throw new InvalidDataException($"Invalid script type rule: {Line}");
            }
            string[] Fields = Line[Prefix.Length..^1].Split(',', StringSplitOptions.TrimEntries);
            if (Fields.Length != 5 || Fields[3].Length < 2 || Fields[3][0] != '"' || Fields[3][^1] != '"')
            {
                throw new InvalidDataException($"Invalid script type rule: {Line}");
            }
            if (!Capabilities.KindTraits.TryGetValue(Fields[0], out int Traits))
            {
                throw new InvalidDataException($"Missing type capability entry for kind '{Fields[0]}'");
            }
            if (!Result.TryAdd(Fields[0], (Fields[3][1..^1], Traits)))
            {
                throw new InvalidDataException($"Duplicate script type rule: {Fields[0]}");
            }
        }
        foreach (string Kind in Capabilities.KindTraits.Keys)
        {
            if (!Result.ContainsKey(Kind))
            {
                throw new InvalidDataException($"Type capability entry for unknown kind '{Kind}'");
            }
        }
        return Result;
    }

    private static bool HasCapability(string TypeClass, string Capability)
        => (Rules[TypeClass].Traits & Capabilities.Mask(Capability)) != 0;

    internal static string ReflectionName(string TypeClass) => Rules[TypeClass].ReflectionName;

    /// <summary>
    /// Whether a struct field has a fixed, byte-mirrorable layout.
    ///
    /// The shared rules only mark flat scalar leaves, because UHT cannot describe
    /// hidden fields, bitfields or editor-only members. A by-value struct field is
    /// therefore admitted only when <paramref name="NestedStructIsMirrorable"/>
    /// proves the referenced struct's complete recursive layout (the exporter's
    /// whitelist).
    /// </summary>
    internal static bool IsMirrorField(
        UhtProperty Property, Func<UhtScriptStruct, bool>? NestedStructIsMirrorable = null)
    {
        // Bitfields share storage with neighbouring flags; a scalar mirror would
        // read and write the wrong bytes even when the storage kind matches.
        if (Property.IsBitfield)
        {
            return false;
        }

        // The UHT mirror filter treats byte-backed enums as byte storage.
        string? TypeClass = Property is UhtByteProperty ? "UInt8" : Classify(Property).TypeClass;
        if (TypeClass == null)
        {
            return false;
        }

        if (HasCapability(TypeClass, "UhtMirrorField"))
        {
            return true;
        }

        // `Struct` deliberately carries no flat mirror bit: a struct-typed field
        // needs the nested layout proof as well as the shared kind rule.
        return TypeClass == "Struct"
            && Property is UhtStructProperty { ScriptStruct: { } Nested }
            && NestedStructIsMirrorable?.Invoke(Nested) == true;
    }

    internal static bool TryGetKind(
        UhtProperty Property, bool ForCallFrame, bool IsContainerElement, out string Kind, out UhtType? Named)
    {
        // Preserve the native kind in call signatures when the property cannot use the aliased frame codec.
        if (ForCallFrame && Property is (UhtAnsiStrProperty or UhtVerseClassProperty))
        {
            Kind = string.Empty;
            Named = null;
            return false;
        }

        // A top-level FByteProperty uses the byte codec, even when its UEnum is declared wider.
        // Keep enum identity inside containers, where the host cannot detach enum-backed leaves.
        if (ForCallFrame && !IsContainerElement && Property is UhtByteProperty)
        {
            Kind = ReflectionName("UInt8");
            Named = null;
            return true;
        }

        var Rule = Classify(Property);
        Named = Rule.Named;
        Kind = Rule.TypeClass is { } TypeClass ? ReflectionName(TypeClass) : string.Empty;
        return Rule.TypeClass != null;
    }

    internal static bool IsPropertyReplacementUnsupported(UhtProperty Property)
        => !SupportsPropertyReplacement(Property, Depth: 1);

    private static bool SupportsPropertyReplacement(UhtProperty Property, int Depth, bool NeedsHash = false)
    {
        // ANSI strings and Verse classes use distinct FProperty classes despite their export spelling.
        if (Depth > MaxReplacementDepth || !string.IsNullOrEmpty(Property.ArrayDimensions)
            || Property is UhtAnsiStrProperty or UhtVerseClassProperty
            || Property.PropertyFlags.HasAnyFlags(EPropertyFlags.BlueprintReadOnly)
            || Property.PropertyExportFlags.HasAnyFlags(UhtPropertyExportFlags.SetterFound)
            || Property.MetaData.ContainsKey("BlueprintSetter"))
        {
            return false;
        }

        // The runtime checks sparse struct fields only when named by a replacement value.
        return Property switch
        {
            UhtOptionalProperty Optional => HasReplacementTraits("Optional", NeedsHash)
                && SupportsPropertyReplacement(Optional.ValueProperty, Depth + 1, NeedsHash),
            UhtArrayProperty Array => HasReplacementTraits("Array", NeedsHash)
                && SupportsPropertyReplacement(Array.ValueProperty, Depth + 1),
            UhtSetProperty Set => HasReplacementTraits("Set", NeedsHash)
                && SupportsPropertyReplacement(Set.ValueProperty, Depth + 1, NeedsHash: true),
            UhtMapProperty Map => HasReplacementTraits("Map", NeedsHash)
                && SupportsPropertyReplacement(Map.KeyProperty, Depth + 1, NeedsHash: true)
                && SupportsPropertyReplacement(Map.ValueProperty, Depth + 1),
            _ => Classify(Property).TypeClass is { } TypeClass && HasReplacementTraits(TypeClass, NeedsHash),
        };
    }

    private static bool HasReplacementTraits(string TypeClass, bool NeedsHash)
        => HasCapability(TypeClass, "PropertyReplacement")
            && (!NeedsHash || HasCapability(TypeClass, "PropertyReplacementHash"));

    internal static (string? TypeClass, UhtType? Named) Classify(UhtProperty Property) => Property switch
    {
        UhtDoubleProperty => ("Double", null),
        // UE constructs FDoubleProperty for both codegen flags.
        UhtLargeWorldCoordinatesRealProperty => ("Double", null),
        UhtFloatProperty => ("Float", null),
        UhtBoolProperty => ("Bool", null),
        UhtByteProperty { Enum: not null } Byte => ("Enum", Byte.Enum),
        UhtByteProperty => ("UInt8", null),
        UhtIntProperty => ("Int32", null),
        UhtUInt32Property => ("UInt32", null),
        UhtInt64Property => ("Int64", null),
        UhtUInt64Property => ("UInt64", null),
        UhtInt16Property => ("Int16", null),
        UhtUInt16Property => ("UInt16", null),
        UhtInt8Property => ("Int8", null),
        UhtStrProperty => ("String", null),
        UhtAnsiStrProperty => ("String", null),
        UhtNameProperty => ("Name", null),
        UhtTextProperty => ("Text", null),
        UhtUtf8StrProperty => ("Utf8String", null),
        UhtEnumProperty EnumProperty => ("Enum", EnumProperty.Enum),
        UhtFieldPathProperty => ("FieldPath", null),
        UhtSoftClassProperty SoftClass => ("SoftClass", SoftClass.MetaClass ?? SoftClass.Class),
        UhtSoftObjectProperty SoftObject => ("SoftObject", SoftObject.Class),
        UhtClassProperty Class => ("Class", Class.MetaClass ?? Class.Class),
        UhtInterfaceProperty Interface => ("Interface", Interface.InterfaceClass),
        UhtWeakObjectPtrProperty Weak => ("WeakObject", Weak.Class),
        UhtLazyObjectPtrProperty Lazy => ("LazyObject", Lazy.Class),
        UhtStructProperty Struct => ("Struct", Struct.ScriptStruct),
        UhtObjectProperty Object => ("Object", Object.Class),
        _ => (null, null),
    };

    internal static string EnumUnderlyingName(UhtEnum Enum) => Enum.UnderlyingType switch
    {
        UhtEnumUnderlyingType.Int8 => "Int8",
        UhtEnumUnderlyingType.Uint8 => "UInt8",
        UhtEnumUnderlyingType.Int16 => "Int16",
        UhtEnumUnderlyingType.Uint16 => "UInt16",
        UhtEnumUnderlyingType.Uint32 => "UInt32",
        UhtEnumUnderlyingType.Int64 => "Int64",
        UhtEnumUnderlyingType.Uint64 => "UInt64",
        _ => "Int32",
    };

    internal static bool EnumIsFlags(UhtEnum Enum) => Enum.EnumFlags.HasAnyFlags(EEnumFlags.Flags);

    internal static bool TryGetScalarLayout(string TypeClass, out uint Size, out uint Align)
    {
        (Size, Align) = TypeClass switch
        {
            "Bool" or "Int8" or "UInt8" => (1u, 1u),
            "Int16" or "UInt16" => (2u, 2u),
            "Int32" or "UInt32" or "Float" => (4u, 4u),
            "Int64" or "UInt64" or "Double" => (8u, 8u),
            _ => (0u, 0u),
        };
        return Size != 0;
    }

    internal static bool TryGetEnumLayout(UhtEnum Enum, out uint Size, out uint Align)
    {
        (Size, Align) = Enum.UnderlyingType switch
        {
            UhtEnumUnderlyingType.Int8 or UhtEnumUnderlyingType.Uint8 => (1u, 1u),
            UhtEnumUnderlyingType.Int16 or UhtEnumUnderlyingType.Uint16 => (2u, 2u),
            UhtEnumUnderlyingType.Int64 or UhtEnumUnderlyingType.Uint64 => (8u, 8u),
            _ => (4u, 4u),
        };
        return true;
    }
}
