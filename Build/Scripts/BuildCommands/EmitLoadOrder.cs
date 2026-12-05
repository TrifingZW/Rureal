using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using AutomationTool;
using Microsoft.Extensions.Logging;

namespace Rureal.Automation.BuildCommands;

/// <summary>生成已暂存 Rureal 模块的显式加载顺序。</summary>
[Help("Emits the explicit load order for staged Rureal modules.")]
[Help("Project=<Path>", "The Unreal project root directory.")]
[Help("Platform=<Name>", "Target platform folder under Binaries/Rust; defaults to the host platform.")]
[Help("Output=<Path>", "Optional output path; defaults to Binaries/Rust/<Platform>/RurealLoadOrder.json.")]
public class EmitLoadOrder : BuildCommand
{
    public override void ExecuteBuild()
    {
        string ProjectRoot = RustStage.NormalizeProjectRoot(ParseRequiredStringParam("Project"));
        string Platform = ParseParamValue("Platform", HostPlatform());
        string Output = ParseParamValue("Output", string.Empty);

        string RuntimeDirectory = Path.Combine(ProjectRoot, "Binaries", "Rust", Platform);
        if (!Directory.Exists(RuntimeDirectory))
        {
            throw new AutomationException($"Rureal runtime directory not found: {RuntimeDirectory}");
        }

        List<LoadEntry> Entries = new List<LoadEntry>();
        foreach (string ManifestPath in Directory.EnumerateFiles(RuntimeDirectory, "*.RurealLoad.json", SearchOption.TopDirectoryOnly))
        {
            LoadEntry? Entry = ReadManifest(ManifestPath);
            if (Entry == null)
            {
                CommandUtils.Logger.LogWarning($"Skipping invalid manifest: {ManifestPath}");
                continue;
            }
            Entries.Add(Entry);
        }

        if (Entries.Count == 0)
        {
            throw new AutomationException($"No valid *.RurealLoad.json manifests found in {RuntimeDirectory}");
        }

        Entries = OrderEntries(Entries);

        string OutputPath = string.IsNullOrWhiteSpace(Output)
            ? Path.Combine(RuntimeDirectory, "RurealLoadOrder.json")
            : Output;

        using MemoryStream Stream = new MemoryStream();
        using (Utf8JsonWriter Writer = new Utf8JsonWriter(Stream, new JsonWriterOptions { Indented = true }))
        {
            Writer.WriteStartObject();
            Writer.WriteNumber("schemaVersion", 1);
            Writer.WriteString("platform", Platform);
            Writer.WriteStartArray("modules");
            foreach (LoadEntry Entry in Entries)
            {
                Writer.WriteStartObject();
                Writer.WriteString("name", Entry.Name);
                Writer.WriteString("library", Entry.Library);
                Writer.WriteNumber("priority", Entry.Priority);
                Writer.WriteBoolean("unloadable", Entry.Unloadable);
                Writer.WriteString("manifest", Path.GetFileName(Entry.ManifestPath));
                Writer.WriteStartArray("dependencies");
                foreach (string Dependency in Entry.Dependencies)
                {
                    Writer.WriteStringValue(Dependency);
                }
                Writer.WriteEndArray();
                Writer.WriteEndObject();
            }
            Writer.WriteEndArray();
            Writer.WriteEndObject();
        }

        File.WriteAllBytes(OutputPath, Stream.ToArray());
        CommandUtils.Logger.LogInformation($"Rureal load order written: {OutputPath} ({Entries.Count} module(s))");
    }

    private static LoadEntry? ReadManifest(string ManifestPath)
    {
        try
        {
            using JsonDocument Document = JsonDocument.Parse(File.ReadAllText(ManifestPath));
            JsonElement Root = Document.RootElement;
            string Name = Root.TryGetProperty("name", out JsonElement NameElement)
                ? NameElement.GetString() ?? string.Empty
                : string.Empty;
            string Library = Root.TryGetProperty("library", out JsonElement LibraryElement)
                ? LibraryElement.GetString() ?? string.Empty
                : string.Empty;
            if (string.IsNullOrWhiteSpace(Name) || string.IsNullOrWhiteSpace(Library))
            {
                return null;
            }

            int Priority = Root.TryGetProperty("priority", out JsonElement PriorityElement)
                ? PriorityElement.GetInt32()
                : 100;
            bool Unloadable = true;
            if (Root.TryGetProperty("unloadable", out JsonElement UnloadableElement))
            {
                Unloadable = UnloadableElement.ValueKind != JsonValueKind.False;
            }

            List<string> Dependencies = new List<string>();
            if (Root.TryGetProperty("dependencies", out JsonElement DependencyElement)
                && DependencyElement.ValueKind == JsonValueKind.Array)
            {
                foreach (JsonElement Dependency in DependencyElement.EnumerateArray())
                {
                    if (Dependency.ValueKind == JsonValueKind.String)
                    {
                        string? DependencyName = Dependency.GetString();
                        if (!string.IsNullOrWhiteSpace(DependencyName))
                        {
                            Dependencies.Add(DependencyName);
                        }
                    }
                }
            }

            return new LoadEntry(ManifestPath, Name, Library, Priority, Unloadable, Dependencies);
        }
        catch (Exception)
        {
            return null;
        }
    }

    private static List<LoadEntry> OrderEntries(List<LoadEntry> Entries)
    {
        Dictionary<string, LoadEntry> ByName = new Dictionary<string, LoadEntry>(StringComparer.Ordinal);
        foreach (LoadEntry Entry in Entries)
        {
            if (!ByName.TryAdd(Entry.Name, Entry))
            {
                throw new AutomationException($"Duplicate Rureal module name: {Entry.Name}");
            }
        }

        foreach (LoadEntry Entry in Entries)
        {
            foreach (string Dependency in Entry.Dependencies)
            {
                if (!ByName.ContainsKey(Dependency))
                {
                    throw new AutomationException($"Module '{Entry.Name}' depends on missing module '{Dependency}'.");
                }
            }
        }

        List<LoadEntry> Ordered = new List<LoadEntry>();
        HashSet<string> Loaded = new HashSet<string>(StringComparer.Ordinal);
        List<LoadEntry> Remaining = Entries
            .OrderBy(Entry => Entry.Priority)
            .ThenBy(Entry => Entry.Name, StringComparer.Ordinal)
            .ToList();

        while (Remaining.Count > 0)
        {
            List<LoadEntry> Ready = new List<LoadEntry>();
            List<LoadEntry> Deferred = new List<LoadEntry>();
            foreach (LoadEntry Entry in Remaining)
            {
                if (Entry.Dependencies.All(Dependency => Loaded.Contains(Dependency)))
                {
                    Ready.Add(Entry);
                }
                else
                {
                    Deferred.Add(Entry);
                }
            }

            if (Ready.Count == 0)
            {
                string Cycle = string.Join(", ", Deferred.Select(Entry => Entry.Name));
                throw new AutomationException($"Rureal module dependency cycle: {Cycle}");
            }

            foreach (LoadEntry Entry in Ready
                         .OrderBy(Entry => Entry.Priority)
                         .ThenBy(Entry => Entry.Name, StringComparer.Ordinal))
            {
                Ordered.Add(Entry);
                Loaded.Add(Entry.Name);
            }
            Remaining = Deferred;
        }

        return Ordered;
    }

    private static string HostPlatform()
    {
        if (OperatingSystem.IsWindows())
        {
            return "Win64";
        }
        if (OperatingSystem.IsMacOS())
        {
            return "Mac";
        }
        return "Linux";
    }

    private sealed record LoadEntry(
        string ManifestPath,
        string Name,
        string Library,
        int Priority,
        bool Unloadable,
        List<string> Dependencies);
}
