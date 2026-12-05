using System;
using System.Diagnostics;
using System.IO;
using AutomationTool;
using Microsoft.Extensions.Logging;

namespace Rureal.Automation.BuildCommands;

/// <summary>
/// 在 UAT 命令中运行 cargo，并保持一致日志与失败契约。
/// </summary>
internal static class RustProcess
{
    /// <summary>
    /// 从用户目录解析 cargo，否则回退到 PATH。
    /// </summary>
    public static string FindCargo()
    {
        string Home = Environment.GetEnvironmentVariable("USERPROFILE")
            ?? Environment.GetEnvironmentVariable("HOME")
            ?? string.Empty;
        string Candidate = OperatingSystem.IsWindows()
            ? Path.Combine(Home, ".cargo", "bin", "cargo.exe")
            : Path.Combine(Home, ".cargo", "bin", "cargo");
        return File.Exists(Candidate) ? Candidate : "cargo";
    }

    /// <summary>
    /// 在指定目录中运行 cargo，进程失败时抛出异常。
    /// </summary>
    public static void Run(string workingDirectory, string arguments)
    {
        if (!Directory.Exists(workingDirectory))
        {
            throw new AutomationException($"Rureal plugin Rust workspace not found: {workingDirectory}");
        }

        using Process Process = new Process();
        Process.StartInfo = new ProcessStartInfo
        {
            FileName = FindCargo(),
            Arguments = arguments,
            WorkingDirectory = workingDirectory,
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            CreateNoWindow = true,
        };

        Process.OutputDataReceived += (_, Event) =>
        {
            if (!string.IsNullOrEmpty(Event.Data))
            {
                CommandUtils.Logger.LogInformation(Event.Data);
            }
        };
        Process.ErrorDataReceived += (_, Event) =>
        {
            if (!string.IsNullOrEmpty(Event.Data))
            {
                CommandUtils.Logger.LogError(Event.Data);
            }
        };

        Process.Start();
        Process.BeginOutputReadLine();
        Process.BeginErrorReadLine();
        Process.WaitForExit();

        if (Process.ExitCode != 0)
        {
            throw new AutomationException($"cargo {arguments} failed with exit code {Process.ExitCode}");
        }
    }
}

/// <summary>
/// `cargo xtask stage` 的共享参数构造。
/// </summary>
internal static class RustStage
{
    /// <summary>
    /// 构造 `cargo xtask stage` 的参数列表。
    /// </summary>
    public static string BuildArguments(
        string projectRoot,
        string package,
        string manifest,
        bool release,
        bool offline,
        bool versioned,
        bool editor,
        string features,
        string dependencies,
        bool notUnloadable,
        bool unloadable)
    {
        string Arguments = "xtask stage --project \"" + projectRoot + "\"";
        if (!string.IsNullOrWhiteSpace(package))
        {
            Arguments += " --package \"" + package + "\"";
        }
        if (!string.IsNullOrWhiteSpace(manifest))
        {
            Arguments += " --manifest \"" + manifest + "\"";
        }
        if (release)
        {
            Arguments += " --release";
        }
        if (offline)
        {
            Arguments += " --offline";
        }
        if (versioned)
        {
            Arguments += " --versioned";
        }
        if (editor)
        {
            Arguments += " --editor";
        }
        if (!string.IsNullOrWhiteSpace(features))
        {
            Arguments += " --features \"" + features + "\"";
        }
        if (!string.IsNullOrWhiteSpace(dependencies))
        {
            foreach (string Dependency in dependencies.Split(
                         ',',
                         StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
            {
                Arguments += " --dependency \"" + Dependency + "\"";
            }
        }
        if (notUnloadable)
        {
            Arguments += " --not-unloadable";
        }
        if (unloadable)
        {
            Arguments += " --unloadable";
        }
        return Arguments;
    }

    /// <summary>
    /// 返回插件的 Rust 工作区目录。
    /// </summary>
    public static string GetPluginRustDirectory(string projectRoot)
    {
        return Path.Combine(projectRoot, "Plugins", "Rureal", "Rust");
    }

    /// <summary>
    /// 接受项目根目录或 .uproject 路径。
    /// </summary>
    public static string NormalizeProjectRoot(string project)
    {
        string FullPath = Path.GetFullPath(project);
        if (FullPath.EndsWith(".uproject", System.StringComparison.OrdinalIgnoreCase))
        {
            return Path.GetDirectoryName(FullPath) ?? FullPath;
        }
        return FullPath;
    }
}
