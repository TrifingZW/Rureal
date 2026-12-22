namespace RurealGlue.Exporter;

/// <summary>导出 JSON 的模式版本；与 `rureal-ir` 的 `SCHEMA_VERSION`/`IR_VERSION` 保持一致。</summary>
internal static class ReflectionSpecs
{
	public const int SchemaVersion = 3;
	public const int IrVersion = 2;
	public const string ExporterVersion = "RurealGlue/0.1.0";
	public const int MaxContainerDepth = 4;
	public const string SchemaIdentityFile = "RurealSchema.json";
}
