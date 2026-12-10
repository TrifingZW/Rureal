# Win64 Isolated Ownership and Lifecycle Tests

Use `Invoke-Win64IsolatedOwnershipTests.ps1` to run these cases in separate disposable Editor processes. Do not run them through a live project's editor console or by selecting a parent automation suite.

## Prerequisites

- Windows x64 and PowerShell 7 or later (`pwsh`).
- The matching prebuilt Win64 Development Editor at `Engine\Binaries\Win64\UnrealEditor-Cmd.exe` (preferred) or `UnrealEditor.exe`.
- A prebuilt Rureal plugin directory with `Rureal.uplugin`, `Binaries\Win64\UnrealEditor.modules`, and the five normal `UnrealEditor-Rureal*.dll` modules declared by the plugin. Its manifest BuildId must match the editor's. That check does not establish that the plugin is current: use a build that includes the test code below and has development automation enabled. Hot-reload binaries are not supported. Use an engine that does not supply a competing Rureal plugin.
- For the class ownership cases, a prebuilt Win64 `rureal_required_typed_bind_fixture.dll` from `Plugins\Rureal\Rust\required-typed-bind-fixture`, with the ABI expected by that editor build and the rollback exports for `OwnedClassEntryRollback`. This is a standalone fixture, not a project runtime DLL. `IdleArray` does not need it.
- For `ScriptModuleUnload`, a prebuilt Win64 `rureal_callback_unload_fixture.dll` from `Plugins\Rureal\Rust\callback-unload-fixture`, built against the same Rureal source as the editor plugin. This case does not use `-FixtureDll`. From the plugin's `Rust` directory, build it with `cargo build --locked --manifest-path callback-unload-fixture/Cargo.toml --target x86_64-pc-windows-msvc`; the DLL goes under `callback-unload-fixture/target/x86_64-pc-windows-msvc/debug/` with the default Cargo target directory.
- A writable local user temp directory. Keep the normal Windows user temp location; the C++ gates check that the project file is beneath `FPlatformProcess::UserTempDir()`. The runner uses `[IO.Path]::GetTempPath()` and rejects reparse points on that path. The full case-local filesystem DDC path must fit Unreal's 119-character limit; the runner checks it before launching the editor.

The runner does not build, stage, or discover missing binaries. The source checkout alone is not enough.

## Usage

From the `RurealTemplate` project root in PowerShell 7, substitute the paths of your prebuilt artifacts:

```powershell
$Runner = '.\Plugins\Rureal\Build\Scripts\Invoke-Win64IsolatedOwnershipTests.ps1'
$Editor = 'D:\UE\Engine\Binaries\Win64\UnrealEditor-Cmd.exe'
$Plugin = 'D:\Prebuilt\Rureal'
$Fixture = 'D:\Prebuilt\rureal_required_typed_bind_fixture.dll'

# All four cases (default).
& $Runner -EditorExecutable $Editor -PluginDirectory $Plugin -FixtureDll $Fixture

# Only the frame-shutdown case.
& $Runner -EditorExecutable $Editor -PluginDirectory $Plugin -Case IdleArray

# Both queued-class cases with a larger per-editor deadline.
& $Runner -EditorExecutable $Editor -PluginDirectory $Plugin -FixtureDll $Fixture `
    -Case OwnedClassQueueCancellation, OwnedClassQueueSuccess -TimeoutSeconds 300

# Only failed-entry rollback.
& $Runner -EditorExecutable $Editor -PluginDirectory $Plugin -FixtureDll $Fixture `
    -Case OwnedClassEntryRollback

# Normal script DLL unload (opt-in; not in the default set).
$UnloadFixture = 'D:\Prebuilt\rureal_callback_unload_fixture.dll'
& $Runner -EditorExecutable $Editor -PluginDirectory $Plugin -UnloadFixtureDll $UnloadFixture `
    -Case ScriptModuleUnload
```

`-TimeoutSeconds` defaults to `180` per editor process (range: `1` to `3600`); copying the inputs is outside that deadline. When invoking from another shell or CI, use `pwsh -NoProfile -File` and treat a nonzero script exit as failure.

## Launch Contract

| Automation path | Disposable project filename | Required opt-in |
| --- | --- | --- |
| `Rureal.Isolated.OwnedContainerFrameShutdown.IdleArray` | `RurealOwnedFrameShutdownFixture.uproject` | `-RurealOwnedFrameShutdownFixture` |
| `Rureal.Interop.LoadedRequiredTypedBind.OwnedClassQueueCancellation` | `RurealOwnedClassQueueFixture.uproject` | `-RurealOwnedClassQueueFixture` |
| `Rureal.Interop.LoadedRequiredTypedBind.OwnedClassQueueSuccess` | `RurealOwnedClassQueueFixture.uproject` | `-RurealOwnedClassQueueFixture` |
| `Rureal.Interop.LoadedRequiredTypedBind.OwnedClassEntryRollback` | `RurealOwnedClassQueueFixture.uproject` | `-RurealOwnedClassQueueFixture` |
| `Rureal.Isolated.ScriptModuleUnload.Shutdown` | `RurealScriptModuleUnloadFixture.uproject` | `-RurealScriptModuleUnloadFixture` |

The gates are in `RsOwnedContainerFrameShutdownTest.cpp`, `RsLoadedRequiredTypedBindFixture.cpp`, and `RsScriptModuleUnloadTest.cpp`. Each launch uses `-unattended`, `-nullrhi`, `-ExecCmds="Automation RunTests <exact path>"`, and `-TestExit="Automation Test Queue Empty"`. The class ownership launches also pass `-RurealRequiredTypedBindDll` with the absolute path to the case-local DLL copy.

The runner launches each case in a new editor process with its own project, user directory, log, and writable filesystem DDC in the case's `D` subdirectory. The compact paths keep the cache within Unreal's path limit without using a shared cache. It copies the Rureal descriptor, editor modules and optional `Config`, `Content`, and `Resources` directories into the disposable project's `Plugins\Rureal`; Unreal discovers it as a project plugin. It does not copy the existing project, project config, or any existing `Binaries\Rust\Win64` runtime. The queue-success test creates and removes its own empty runtime directory to exercise queue processing. For `ScriptModuleUnload` only, the launcher stages the dedicated DLL and a single unloadable Development Editor manifest in the disposable project's `Binaries\Rust\Win64` before launch.

## Rollback Coverage

`OwnedClassEntryRollback` refuses to run again in the same process or with a staged runtime directory, discovered manifests, loaded or failed modules, queued or compiled classes, script instances, active tasks, or an Editor host lifecycle transition. It invokes the standalone DLL's fixture entry and shutdown exports through production `RunModuleEntry` on a fresh, uninitialized host. The valid Rust-owned descriptor must be queued without publication or release. The Rust shutdown hook must observe exactly one release callback and one allocation drop, and the post-entry checks require an empty queue, no published class, and no additional releases.

The DLL stays resident until process exit once entry is attempted. The test does not initialize or shut down either host, stage a module, or exercise `LoadModule`, manifest discovery, or host-managed DLL loading and unloading.

## Script Module Unload Coverage

The Rureal plugin starts normally and the production host discovers and loads the fixture through its manifest. On the game thread the test requires that this is the only loaded script module, that it is unloadable, and that the host has no live script instances. It confirms that the fixture class is published and its `Ping` function has a Rust invocation binding. It retains the reflected class and function across the public `FRurealRuntimeHost::Shutdown()` call. Afterward the class lookup must miss, the retained function's `RustBinding` must be null, and the host must report no loaded modules or manifests. The test never invokes `Ping` or any copied DLL address.

Separately, `GetModuleHandleExW` looks up the full staged DLL path with `GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT`. Before shutdown it must return the same module handle the host owns. Before the editor exits and after shutdown it must report `ERROR_MOD_NOT_FOUND`. If Windows still sees the image or the query produces another error, the test fails even if the host checks pass. This covers normal shutdown of the Rust script DLL, not hot reload or unloading `UnrealEditor-Rureal.dll` itself.

## Results

The runner prints a unique `RO-<guid>` evidence root beneath user temp. The case subdirectories are `ia` for `IdleArray`, `qc` for `OwnedClassQueueCancellation`, `qs` for `OwnedClassQueueSuccess`, `er` for `OwnedClassEntryRollback`, and `su` for `ScriptModuleUnload`. Each holds the disposable project, the `Editor.log` if the child wrote one, and `result.json` with the exact test path, cache path, command arguments, process ID, exit code and failure reason. A pass requires a zero editor exit code and these records in order in that launch's fresh log:

1. Exactly one `LogAutomationController` test start, for the exact requested `Path`.
2. Exactly one `LogAutomationController` test completion, with `Result={Success}` and the same exact `Path`.
3. Exactly one `LogAutomationCommandLine` queue-empty summary, reporting `1 tests performed.`

Neither a successful completion without the queue summary nor a queue-empty message on its own counts as a pass. `ScriptModuleUnload` additionally requires exactly one `Script module unload fixture: Windows loader confirmed DLL absent.` log record between test start and completion. Its `result.json` reports `dllUnloadEvidence: "WindowsLoader"` only when the runner accepts the successful unload test and its log; host registry cleanup alone does not count.

On timeout the runner requests termination of only the editor process it started and its descendants. It never searches for or stops existing editors. It normally continues with the other selected cases and fails the overall invocation if any case fails. Input preflight errors stop before launch. The runner preserves all case directories, including failures; after reviewing the evidence and confirming the launched editor has exited, you can delete the printed temp directory.

If no completion is present, look for plugin discovery, missing module, or ABI errors in `Editor.log`. If the editor reports no matching tests, check that the binaries contain the gated cases, the project resides under Unreal's user temp directory, and the logged command line matches the launch contract above.
