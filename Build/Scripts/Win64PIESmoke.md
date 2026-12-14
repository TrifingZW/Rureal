# Win64 PIE Smoke

Use `Invoke-Win64PIESmoke.ps1` to run `rureal.TestPIE` in one dedicated headless editor and validate the real PIE lifecycle records. Do not run the smoke from a live editor console, and do not reuse an older log: the runner only certifies the launch it started, with a new user directory and a new absolute log.

## Prerequisites

- Windows x64 and PowerShell 7 or later (`pwsh`).
- A prebuilt Unreal Engine 5.8.4 Win64 Development Editor at `Engine\Binaries\Win64\UnrealEditor-Cmd.exe` (preferred) or `UnrealEditor.exe`. The runner reads `Engine\Build\Build.version` and refuses any other 5.x version.
- A prebuilt Rureal plugin directory with `Rureal.uplugin`, `Binaries\Win64\UnrealEditor.modules`, and the five normal `UnrealEditor-Rureal*.dll` modules declared by the plugin. Its manifest BuildId must match the editor's. Hot-reload binaries are not supported.
- The same plugin directory the project loads: `<Project>\Plugins\Rureal`. The runner refuses a different directory.
- The project's staged Rust runtime and `<module>.Development.Editor.RurealLoad.json` already present under `Binaries\Rust\Win64`. The runner does not build, stage, or discover missing binaries.
- A writable user temp directory for the default fresh user directory.

The source checkout alone is not enough. Treat the prebuilt plugin, the staged Rust module, and the project as one certified input set.

## Usage

From the project root in PowerShell 7, substitute the paths of the prebuilt artifacts:

```powershell
$Runner = '.\Plugins\Rureal\Build\Scripts\Invoke-Win64PIESmoke.ps1'
$Editor = 'C:\Program Files\Epic Games\UE_5.8\Engine\Binaries\Win64\UnrealEditor-Cmd.exe'
$Plugin = '.\Plugins\Rureal'
$Project = '.\RurealExample.uproject'

& $Runner -EditorExecutable $Editor -PluginDirectory $Plugin -ProjectFile $Project `
    -LogPath 'D:\Evidence\RurealPIESmoke.log' `
    -EvidencePath 'D:\Evidence\RurealPIESmoke.evidence.json'
```

`-LogPath` and `-EvidencePath` must be absolute and must not exist yet. When omitted, the log is written to `<Project>\Saved\Logs\RurealPIESmoke-<UTC timestamp>-<id>.log` and the evidence to `<LogPath>.evidence.json`. `-UserDirectory` must be new or empty; when omitted, a `RP-<guid>` directory is created beneath the normal user temp path. `-TimeoutSeconds` defaults to `300` (range: `1` to `3600`). A nonzero exit is a failure, so CI can rely on either the exit code or the evidence status.

## Launch Contract

The runner starts one editor process with:

```
"<Project>.uproject"
-unattended -NoWrite -nop4 -nosplash -nullrhi -NoCrashReportClient -forcelogflush
-userdir="<new user directory>"
-abslog="<absolute new log>"
-ExecCmds="rureal.TestPIE"
```

`UE_SKIP_UBT_SDK_SETUP=1` is set for the child so a prebuilt launch does not start UBT for platform SDK validation. The smoke itself requires `-unattended` and `-NoWrite` and the exact `ExecCmds` value; it requests a Standalone, single-process, one-client PIE session through `GEditor->RequestPlaySession`.

## Gates

A pass requires a zero editor exit code and every record below in the same launch's fresh log. The runner evaluates all gates and reports each one, instead of stopping at the first failure.

1. Exactly one `PIE smoke: PIE instance=0 world=…UEDPIE_0_…` record.
2. For `World`, `GameInstance`, and `LocalPlayer`: exactly two dispatch records each, the observe and the shutdown record, with the same instance id, `initialize=1`, `outOfOrder=0`, and `deinitialize=0` then `deinitialize=1`. `World` must also report `begin=1`; `GameInstance` and `LocalPlayer` report `begin=0` because only the world hook begins play.
3. Exactly one `PIE smoke: instances=1 beginPlay=<n> tick=<n>.` record with both counters greater than zero. `instances` is the number of script instances added after the smoke actor is spawned; PIE lifecycle probes created earlier are the baseline and are not counted.
4. Exactly one `PIE smoke: timer fired=0 released=1 cancel=1 unregistered=1.` record.
5. Exactly one `PIE smoke: PASSED.` record, no `PIE smoke: FAILED (…)` record, no `Assertion failed` text, and no `=>` text.
6. Record order: PIE instance, first dispatch record, actor dispatch summary, last dispatch record, timer release, pass. Lifecycle observe records precede the summary; shutdown records follow it.

The gates are implemented by `Source/RurealEditor/Private/Diagnostics/RsPIESmoke.cpp` and `RsPieLifecycle.cpp`. Neither a pass record without the lifecycle records nor a complete dispatch without the pass record counts as a pass.

## Results

The evidence JSON records the target, project, plugin directory, plugin manifest and module DLLs, plugin and editor BuildIds, engine version, user directory, command line, process id, exit code, log and evidence paths, the per-gate result, and the matched key lines with their log line numbers. `status` is `Passed` only when every gate passed; otherwise it is `Failed` with an `error`.

An editor process can exit with code 0 even when the smoke logged a failure, because the smoke requests a non-forced exit. Always read the gates and the evidence status; the exit code alone does not prove a pass.

If the log is missing, check plugin discovery, the staged Rust manifest identity, and the absolute `-abslog` path. If the actor dispatch summary reports zero counters or a script-instance count above one, inspect the project's Rust module manifest: the smoke deliberately enables the spawned actor's tick function and counts only the script instance added by that spawn; the BeginPlay and Tick entries it counts must be exposed by the actor class.
