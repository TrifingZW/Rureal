using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using AutomationTool;
using Microsoft.Extensions.Logging;

namespace Rureal.Automation.BuildCommands;

/// <summary>运行工作区的 Cargo 别名；按 argv 传递路径与目标名，不拼接 shell 命令。</summary>
internal static class RustProcess
{
    private static string FindCargo()
    {
        string? Home = Environment.GetEnvironmentVariable("CARGO_HOME");
        if (string.IsNullOrWhiteSpace(Home))
        {
            Home = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".cargo");
        }
        string Candidate = Path.Combine(Home, "bin", OperatingSystem.IsWindows() ? "cargo.exe" : "cargo");
        return Path.IsPathFullyQualified(Candidate) && File.Exists(Candidate) ? Candidate : "cargo";
    }

    public static void Run(string workingDirectory, IEnumerable<string> arguments)
    {
        if (!Directory.Exists(workingDirectory))
        {
            throw new AutomationException($"Rureal plugin Rust workspace not found: {workingDirectory}");
        }
        using Process Process = new();
        Process.StartInfo = new ProcessStartInfo
        {
            FileName = FindCargo(),
            WorkingDirectory = workingDirectory,
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            CreateNoWindow = true,
        };
        foreach (string Argument in arguments)
        {
            Process.StartInfo.ArgumentList.Add(Argument);
        }
        // Cargo 的正常进度也在 stderr；只根据退出码判定 UAT 失败。
        DataReceivedEventHandler Forward = (_, Event) =>
        {
            if (!string.IsNullOrEmpty(Event.Data))
            {
                CommandUtils.Logger.LogInformation("{CargoOutput}", Event.Data);
            }
        };
        Process.OutputDataReceived += Forward;
        Process.ErrorDataReceived += Forward;
        Process.Start();
        Process.BeginOutputReadLine();
        Process.BeginErrorReadLine();
        Process.WaitForExit();
        if (Process.ExitCode != 0)
        {
            throw new AutomationException($"Rureal cargo xtask failed with exit code {Process.ExitCode}");
        }
    }
}

internal static class RustStage
{
    public static string GetPluginRustDirectory(string projectRoot) =>
        Path.Combine(projectRoot, "Plugins", "Rureal", "Rust");

    /// <summary>接受项目根目录或 .uproject 路径。</summary>
    public static string NormalizeProjectRoot(string project)
    {
        string FullPath = Path.GetFullPath(project);
        return FullPath.EndsWith(".uproject", StringComparison.OrdinalIgnoreCase)
            ? Path.GetDirectoryName(FullPath) ?? FullPath
            : FullPath;
    }
}
