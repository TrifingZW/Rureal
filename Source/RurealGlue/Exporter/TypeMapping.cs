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
    private const int UhtMirrorField = 64;
    private const int PropertyReplacement = 256;
    private const int PropertyReplacementHash = 512;
    private const int MaxReplacementDepth = 32;
    private static readonly Dictionary<string, (string ReflectionName, int Traits)> Rules = LoadRules();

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
            if (Fields.Length != 6 || Fields[3].Length < 2 || Fields[3][0] != '"' || Fields[3][^1] != '"')
            {
                throw new InvalidDataException($"Invalid script type rule: {Line}");
            }
            Result.Add(Fields[0], (Fields[3][1..^1], int.Parse(Fields[5], CultureInfo.InvariantCulture)));
        }
        return Result;
    }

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

        if ((Rules[TypeClass].Traits & UhtMirrorField) != 0)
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
    {
        int Required = NeedsHash ? PropertyReplacement | PropertyReplacementHash : PropertyReplacement;
        return (Rules[TypeClass].Traits & Required) == Required;
    }

    private static (string? TypeClass, UhtType? Named) Classify(UhtProperty Property) => Property switch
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
}
