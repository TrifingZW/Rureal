using System.Text;

namespace RurealGlue.Exporter;

/// <summary>与 rureal-codegen 的路径组件编码保持一致。</summary>
public static class PathEncoding
{
    public static string EncodePathComponent(string Component)
    {
        StringBuilder Encoded = new(Component.Length);
        foreach (byte Value in Encoding.UTF8.GetBytes(Component))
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
