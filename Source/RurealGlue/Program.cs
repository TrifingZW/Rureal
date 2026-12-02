using System;
using EpicGames.UHT.Tables;
using EpicGames.UHT.Utils;
using RurealGlue.Exporter;

/// <summary>
/// 为 Rureal Rust 绑定生成器导出 UHT 反射 JSON。
/// 输出写入 Intermediate/Rureal/Reflection，仅在内容发生变化时重写。
/// </summary>
[UnrealHeaderTool]
public static class Program
{
    /// <summary>
    /// UHT 导出器入口；失败会报告给 UHT 会话。
    /// </summary>
    [UhtExporter(
        Name = "RurealGlue",
        Description = "Exports Rureal reflection JSON (schema v1).",
        Options = UhtExporterOptions.Default,
        ModuleName = "Engine")]
    private static void Main(IUhtExportFactory Factory)
    {
        try
        {
            ReflectionExporter.Export(Factory);
        }
        catch (Exception Exception)
        {
            Factory.Session.LogError($"RurealGlue export failed: {Exception}");
        }
    }
}
