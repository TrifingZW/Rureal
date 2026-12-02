using System.Collections.Generic;
using EpicGames.Core;
using EpicGames.UHT.Types;

namespace RurealGlue.Exporter;

/// <summary>将 UHT 属性类型映射为生成器理解的 JSON kind 名称。</summary>
internal static class TypeMapping
{
    /// <summary>
    /// 函数的每个参数及返回值是否都能映射为受支持的 JSON kind。
    /// </summary>
    public static bool IsSupported(UhtFunction Function, ISet<string> exportedStructs)
    {
        // CustomThunk 函数使用通配参数与引擎生成的跳板，无法通过反射参数帧稳定调用。
        if ((Function.FunctionExportFlags & UhtFunctionExportFlags.CustomThunk) != 0)
        {
            return false;
        }

        foreach (UhtProperty Parameter in Function.Properties)
        {
            if (HasAllFlags(Parameter.PropertyFlags, EPropertyFlags.ReturnParm))
            {
                continue;
            }

            if (!IsSupportedProperty(Parameter, allowContainer: true, exportedStructs))
            {
                return false;
            }
        }

        return Function.ReturnProperty == null
            || IsSupportedProperty(Function.ReturnProperty, allowContainer: true, exportedStructs);
    }

    /// <summary>判断单个属性能否由生成器表达；容器仅允许作为参数与非容器元素。</summary>
    public static bool IsSupportedProperty(
        UhtProperty Property,
        bool allowContainer,
        ISet<string> exportedStructs)
    {
        if (!TryGetKind(Property, out string Kind, out string? TypeName))
        {
            return false;
        }

        switch (Property)
        {
            case UhtArrayProperty Array:
                return allowContainer && !IsContainer(Array.ValueProperty) && IsSupportedElement(Array.ValueProperty);
            case UhtSetProperty Set:
                return allowContainer && !IsContainer(Set.ValueProperty) && IsSupportedElement(Set.ValueProperty);
            case UhtMapProperty Map:
                return allowContainer
                    && !IsContainer(Map.KeyProperty)
                    && !IsContainer(Map.ValueProperty)
                    && IsSupportedElement(Map.KeyProperty)
                    && IsSupportedElement(Map.ValueProperty);
            case UhtStructProperty:
                return TypeName != null && exportedStructs.Contains(TypeName);
            default:
                return true;
        }
    }

    private static bool IsContainer(UhtProperty Property)
    {
        return Property is UhtArrayProperty or UhtSetProperty or UhtMapProperty;
    }

    private static bool IsSupportedElement(UhtProperty Property)
    {
        if (!TryGetKind(Property, out string Kind, out _))
        {
            return false;
        }

        return Kind is not ("array" or "set" or "map" or "struct" or "delegate");
    }

    /// <summary>将单个 UHT 属性映射为 JSON kind 名称及可选的类型名。</summary>
    public static bool TryGetKind(UhtProperty Property, out string Kind, out string? TypeName)
    {
        Kind = string.Empty;
        TypeName = null;

        switch (Property)
        {
            case UhtDoubleProperty:
                Kind = "double";
                return true;
            case UhtLargeWorldCoordinatesRealProperty:
                Kind = "double";
                return true;
            case UhtFloatProperty:
                Kind = "float";
                return true;
            case UhtBoolProperty:
                Kind = "bool";
                return true;
            case UhtByteProperty:
                Kind = "uint8";
                return true;
            case UhtIntProperty:
                Kind = "int32";
                return true;
            case UhtInt64Property:
                Kind = "int64";
                return true;
            case UhtUInt64Property:
                Kind = "uint64";
                return true;
            case UhtInt16Property:
                Kind = "int16";
                return true;
            case UhtUInt16Property:
                Kind = "uint16";
                return true;
            case UhtInt8Property:
                Kind = "int8";
                return true;
            case UhtStrProperty:
                Kind = "string";
                return true;
            case UhtNameProperty:
                Kind = "name";
                return true;
            case UhtTextProperty:
                Kind = "text";
                return true;
            case UhtUtf8StrProperty:
                Kind = "utf8_string";
                return true;
            case UhtArrayProperty:
                Kind = "array";
                return true;
            case UhtSetProperty:
                Kind = "set";
                return true;
            case UhtMapProperty:
                Kind = "map";
                return true;
            case UhtEnumProperty EnumProperty:
                Kind = "enum";
                TypeName = EnumProperty.Enum.SourceName;
                return true;
            case UhtSoftClassProperty SoftClassProperty:
                Kind = "soft_class";
                TypeName = SoftClassProperty.Class.SourceName;
                return true;
            case UhtSoftObjectProperty SoftObjectProperty:
                Kind = "soft_object";
                TypeName = SoftObjectProperty.Class.SourceName;
                return true;
            case UhtClassProperty ClassProperty:
                Kind = "class";
                TypeName = ClassProperty.Class.SourceName;
                return true;
            case UhtWeakObjectPtrProperty WeakObjectProperty:
                Kind = "object";
                TypeName = WeakObjectProperty.Class.SourceName;
                return true;
            case UhtLazyObjectPtrProperty LazyObjectProperty:
                Kind = "object";
                TypeName = LazyObjectProperty.Class.SourceName;
                return true;
            case UhtInterfaceProperty InterfaceProperty:
                Kind = "interface";
                TypeName = InterfaceProperty.InterfaceClass?.SourceName;
                return true;
            case UhtStructProperty StructProperty:
                Kind = "struct";
                TypeName = StructProperty.ScriptStruct.SourceName;
                return true;
            case UhtObjectProperty ObjectProperty:
                Kind = "object";
                TypeName = ObjectProperty.Class.SourceName;
                return true;
            default:
                return false;
        }
    }

    /// <summary><paramref name="Flags"/> 中的每个标志是否都已设置。</summary>
    public static bool HasAllFlags(EFunctionFlags Value, EFunctionFlags Flags)
    {
        return (Value & Flags) == Flags;
    }

    /// <summary><paramref name="Flags"/> 中的每个标志是否都已设置。</summary>
    public static bool HasAllFlags(EPropertyFlags Value, EPropertyFlags Flags)
    {
        return (Value & Flags) == Flags;
    }
}
