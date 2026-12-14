#Requires -Version 7.0
<#
.SYNOPSIS
    Runs isolated Win64 Rureal ownership and module lifecycle automation with prebuilt binaries.
.DESCRIPTION
    Creates one disposable project and launches one editor per selected case. Keeps
    the projects, logs and results under the current user's temp directory.
    See Win64IsolatedOwnershipTests.md for prerequisites and examples.
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory)] [string] $EditorExecutable,
    [Parameter(Mandatory)] [string] $PluginDirectory,
    [string] $FixtureDll,
    [string] $UnloadFixtureDll,
    [ValidateNotNullOrEmpty()]
    [ValidateSet('IdleArray', 'OwnedClassQueueCancellation', 'OwnedClassQueueSuccess', 'OwnedClassEntryRollback', 'ScriptModuleUnload', 'Reload')]
    [string[]] $Case = @('IdleArray', 'OwnedClassQueueCancellation', 'OwnedClassQueueSuccess', 'OwnedClassEntryRollback'),
    [ValidateRange(1, 3600)] [int] $TimeoutSeconds = 180
)

$ErrorActionPreference = 'Stop'

function Assert-NoReparsePoint([IO.FileSystemInfo] $Item) {
    if ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Reparse points are not supported: $($Item.FullName)"
    }
}

function Get-RegularFile([string] $Path) {
    $Item = Get-Item -LiteralPath $Path -Force
    if ($Item -isnot [IO.FileInfo] -or $Item.Length -eq 0) {
        throw "Expected a nonempty filesystem file: $Path"
    }
    Assert-NoReparsePoint $Item
    return $Item.FullName
}

function Copy-PluginTree([string] $Source, [string] $Destination) {
    Assert-NoReparsePoint (Get-Item -LiteralPath $Source -Force)
    $null = [IO.Directory]::CreateDirectory($Destination)
    foreach ($Item in Get-ChildItem -LiteralPath $Source -Force) {
        Assert-NoReparsePoint $Item
        $Target = Join-Path $Destination $Item.Name
        if ($Item.PSIsContainer) {
            Copy-PluginTree $Item.FullName $Target
        } else {
            [IO.File]::Copy($Item.FullName, $Target)
        }
    }
}

function Stop-FixtureProcess([Diagnostics.Process] $Process) {
    if (!$Process.HasExited) {
        try {
            $Process.Kill($true)
        } catch [InvalidOperationException] {
            if (!$Process.HasExited) { throw }
        }
        if (!$Process.WaitForExit(5000)) {
            throw "Editor PID $($Process.Id) did not exit after termination was requested."
        }
    }
}

function Assert-TestSuccess([string] $LogPath, [string] $TestPath, [bool] $RequireDllUnload, [bool] $RequireDllReload) {
    $null = Get-RegularFile $LogPath
    $LogPrefix = '^(?:\[[^\]]*\]\s*)*'
    $ControllerPrefix = $LogPrefix + 'LogAutomationController: (?:[A-Za-z]+: )?'
    $StartPattern = $ControllerPrefix + 'Test Started\.'
    $CompletionPattern = $ControllerPrefix + 'Test Completed\. Result='
    $PathSuffix = ' Name=\{[^}]+\} Path=\{' + [regex]::Escape($TestPath) + '\}\s*$'

    $Starts = @(Select-String -LiteralPath $LogPath -Pattern $StartPattern -CaseSensitive)
    if ($Starts.Count -ne 1 -or $Starts[0].Line -cnotmatch ($StartPattern + $PathSuffix)) {
        throw "Expected exactly one automation start, for $TestPath. See $LogPath"
    }

    $Completions = @(Select-String -LiteralPath $LogPath -Pattern $CompletionPattern -CaseSensitive)
    $SuccessPattern = $CompletionPattern + '\{Success\}' + $PathSuffix
    if ($Completions.Count -ne 1 -or $Completions[0].Line -cnotmatch $SuccessPattern -or
        $Completions[0].LineNumber -le $Starts[0].LineNumber) {
        throw "Expected exactly one automation completion, with Success after the start of $TestPath. See $LogPath"
    }

    $QueuePattern = $LogPrefix + 'LogAutomationCommandLine: (?:[A-Za-z]+: )?\.\.\.Automation Test Queue Empty\b'
    $QueueSummaries = @(Select-String -LiteralPath $LogPath -Pattern $QueuePattern -CaseSensitive)
    if ($QueueSummaries.Count -ne 1 -or $QueueSummaries[0].Line -cnotmatch ($QueuePattern + ' 1 tests performed\.\s*$') -or
        $QueueSummaries[0].LineNumber -le $Completions[0].LineNumber) {
        throw "Expected exactly one automation queue-empty summary, reporting 1 test after the successful completion of $TestPath. See $LogPath"
    }

    if ($RequireDllUnload) {
        $UnloadPattern = $LogPrefix + 'LogRureal: (?:Display: )?Script module unload fixture: Windows loader confirmed DLL absent\.\s*$'
        $UnloadRecords = @(Select-String -LiteralPath $LogPath -Pattern $UnloadPattern -CaseSensitive)
        if ($UnloadRecords.Count -ne 1 -or $UnloadRecords[0].LineNumber -le $Starts[0].LineNumber -or
            $UnloadRecords[0].LineNumber -ge $Completions[0].LineNumber) {
            throw "Expected one in-test Windows DLL absence record for $TestPath. See $LogPath"
        }
    }

    if ($RequireDllReload) {
        $ReloadPattern = $LogPrefix + 'LogRureal: (?:Display: )?Script module reload fixture: DLL reloaded and class re-registered\.\s*$'
        $SecondUnloadPattern = $LogPrefix + 'LogRureal: (?:Display: )?Script module reload fixture: Windows loader confirmed DLL absent after second shutdown\.\s*$'
        $ReloadRecords = @(Select-String -LiteralPath $LogPath -Pattern $ReloadPattern -CaseSensitive)
        if ($ReloadRecords.Count -ne 1 -or $ReloadRecords[0].LineNumber -le $Starts[0].LineNumber -or
            $ReloadRecords[0].LineNumber -ge $Completions[0].LineNumber) {
            throw "Expected one in-test DLL reload and class re-registration record for $TestPath. See $LogPath"
        }
        $SecondUnloadRecords = @(Select-String -LiteralPath $LogPath -Pattern $SecondUnloadPattern -CaseSensitive)
        if ($SecondUnloadRecords.Count -ne 1 -or $SecondUnloadRecords[0].LineNumber -le $Starts[0].LineNumber -or
            $SecondUnloadRecords[0].LineNumber -ge $Completions[0].LineNumber) {
            throw "Expected one in-test Windows DLL absence record after the second shutdown for $TestPath. See $LogPath"
        }
        if ($ReloadRecords[0].LineNumber -ge $SecondUnloadRecords[0].LineNumber) {
            throw "Expected DLL reload evidence before the second DLL absence record for $TestPath. See $LogPath"
        }
    }
}

if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
    throw 'This runner requires x64 PowerShell on Windows.'
}

$EditorExecutable = Get-RegularFile $EditorExecutable
$EditorFile = [IO.FileInfo]::new($EditorExecutable)
if ($EditorFile.Name -notin @('UnrealEditor-Cmd.exe', 'UnrealEditor.exe') -or
    $EditorFile.Directory.Name -ne 'Win64' -or $EditorFile.Directory.Parent.Name -ne 'Binaries') {
    throw 'EditorExecutable must be an existing Engine/Binaries/Win64/UnrealEditor-Cmd.exe or UnrealEditor.exe.'
}
$EditorManifestPath = Get-RegularFile (Join-Path $EditorFile.DirectoryName 'UnrealEditor.modules')
$EditorManifest = Get-Content -LiteralPath $EditorManifestPath -Raw | ConvertFrom-Json -AsHashtable

$Plugin = Get-Item -LiteralPath $PluginDirectory -Force
if ($Plugin -isnot [IO.DirectoryInfo]) {
    throw 'PluginDirectory must be the prebuilt Rureal plugin root, not a project or Plugins directory.'
}
Assert-NoReparsePoint $Plugin
$PluginDescriptor = Get-RegularFile (Join-Path $Plugin.FullName 'Rureal.uplugin')
$PluginWin64 = Join-Path $Plugin.FullName 'Binaries/Win64'
$PluginManifestPath = Get-RegularFile (Join-Path $PluginWin64 'UnrealEditor.modules')
$PluginManifest = Get-Content -LiteralPath $PluginManifestPath -Raw | ConvertFrom-Json -AsHashtable
if (!$EditorManifest.BuildId -or $EditorManifest.BuildId -cne $PluginManifest.BuildId) {
    throw 'The editor and prebuilt Rureal UnrealEditor.modules BuildId values must match.'
}
$PluginFiles = @($PluginManifestPath)
foreach ($Module in 'Rureal', 'RurealBinds', 'RurealAsyncBlueprint', 'RurealEditor', 'RurealUtilities') {
    $Name = "UnrealEditor-$Module.dll"
    if ($PluginManifest.Modules[$Module] -cne $Name) {
        throw "Expected $Name in $PluginManifestPath. Supply a regular Development Editor build, not a hot reload."
    }
    $PluginFiles += Get-RegularFile (Join-Path $PluginWin64 $Name)
}

$Cases = @($Case | Select-Object -Unique)
if ($Cases | Where-Object { $_ -like 'OwnedClass*' }) {
    if (!$FixtureDll) {
        throw 'FixtureDll is required for the isolated class ownership cases.'
    }
    $FixtureDll = Get-RegularFile $FixtureDll
    if ([IO.Path]::GetExtension($FixtureDll) -ne '.dll') {
        throw 'FixtureDll must be an existing standalone Win64 fixture DLL.'
    }
}

$UnloadModuleName = 'rureal_callback_unload_fixture'
$UnloadLibraryName = "$UnloadModuleName.dll"
if ('ScriptModuleUnload' -in $Cases -or 'Reload' -in $Cases) {
    if (!$UnloadFixtureDll) {
        throw 'UnloadFixtureDll is required for ScriptModuleUnload and Reload.'
    }
    $UnloadFixtureDll = Get-RegularFile $UnloadFixtureDll
    if ([IO.Path]::GetFileName($UnloadFixtureDll) -ne $UnloadLibraryName) {
        throw "UnloadFixtureDll must be a prebuilt $UnloadLibraryName."
    }
}

$TempDirectory = [IO.Path]::GetTempPath()
for ($Parent = [IO.DirectoryInfo]::new($TempDirectory); $null -ne $Parent; $Parent = $Parent.Parent) {
    Assert-NoReparsePoint $Parent
}
$RunDirectory = Join-Path $TempDirectory ('RO-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $RunDirectory
Write-Host "Evidence: $RunDirectory"

$CaseDirectoryNames = @{
    IdleArray = 'ia'
    OwnedClassQueueCancellation = 'qc'
    OwnedClassQueueSuccess = 'qs'
    OwnedClassEntryRollback = 'er'
    ScriptModuleUnload = 'su'
    Reload = 'rl'
}
$Failed = @()
foreach ($SelectedCase in $Cases) {
    $IsFrameCase = $SelectedCase -eq 'IdleArray'
    $IsUnloadCase = $SelectedCase -eq 'ScriptModuleUnload'
    $IsReloadCase = $SelectedCase -eq 'Reload'
    $IsUnloadFixtureCase = $IsUnloadCase -or $IsReloadCase
    if ($IsReloadCase) {
        $ProjectName = 'RurealScriptModuleUnloadFixture'
        $TestPath = 'Rureal.Isolated.ScriptModuleUnload.Reload'
    } elseif ($IsUnloadCase) {
        $ProjectName = 'RurealScriptModuleUnloadFixture'
        $TestPath = 'Rureal.Isolated.ScriptModuleUnload.Shutdown'
    } elseif ($IsFrameCase) {
        $ProjectName = 'RurealOwnedFrameShutdownFixture'
        $TestPath = 'Rureal.Isolated.OwnedContainerFrameShutdown.IdleArray'
    } else {
        $ProjectName = 'RurealOwnedClassQueueFixture'
        $TestPath = "Rureal.Interop.LoadedRequiredTypedBind.$SelectedCase"
    }

    $CaseDirectory = Join-Path $RunDirectory $CaseDirectoryNames[$SelectedCase]
    $ProjectFile = Join-Path $CaseDirectory "$ProjectName.uproject"
    $LogPath = Join-Path $CaseDirectory 'Editor.log'
    $UserDirectory = Join-Path $CaseDirectory 'User'
    $CacheDirectory = Join-Path $CaseDirectory 'D'
    $Result = [ordered] @{
        test = $TestPath
        status = 'Failed'
        project = $ProjectFile
        log = $LogPath
        cache = $CacheDirectory
        editor = $EditorExecutable
        plugin = $Plugin.FullName
        buildId = $PluginManifest.BuildId
        fixtureDll = if ($IsUnloadFixtureCase) { $UnloadFixtureDll } elseif (!$IsFrameCase) { $FixtureDll }
        timeoutSeconds = $TimeoutSeconds
        arguments = $null
        processId = $null
        exitCode = $null
        error = $null
    }
    if ($IsUnloadFixtureCase) {
        $Result['dllUnloadEvidence'] = $null
    }
    if ($IsReloadCase) {
        $Result['dllReloadEvidence'] = $null
    }
    $null = [IO.Directory]::CreateDirectory($CaseDirectory)
    $Process = $null
    try {
        # UE rejects longer filesystem DDC roots before automation starts.
        if ($CacheDirectory.Length -gt 119) {
            throw "The isolated filesystem DDC path exceeds Unreal's 119-character limit: $CacheDirectory"
        }

        $LocalPlugin = Join-Path $CaseDirectory 'Plugins/Rureal'
        $LocalWin64 = Join-Path $LocalPlugin 'Binaries/Win64'
        $null = [IO.Directory]::CreateDirectory($LocalWin64)
        [IO.File]::Copy($PluginDescriptor, (Join-Path $LocalPlugin 'Rureal.uplugin'))
        foreach ($Source in $PluginFiles) {
            [IO.File]::Copy($Source, (Join-Path $LocalWin64 ([IO.Path]::GetFileName($Source))))
        }
        foreach ($Name in 'Config', 'Content', 'Resources') {
            $Source = Join-Path $Plugin.FullName $Name
            if (Test-Path -LiteralPath $Source -PathType Container) {
                Copy-PluginTree $Source (Join-Path $LocalPlugin $Name)
            }
        }
        @{
            FileVersion = 3
            Plugins = @(@{ Name = 'Rureal'; Enabled = $true })
        } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $ProjectFile

        $ConfigDirectory = Join-Path $CaseDirectory 'Config'
        $null = [IO.Directory]::CreateDirectory($ConfigDirectory)
        @'
[RurealIsolatedDDC]
Root=(Type=KeyLength, Length=120, Inner=Local)
Local=(Type=FileSystem, ReadOnly=false, Path=%GAMEDIR%D)
'@ | Set-Content -LiteralPath (Join-Path $ConfigDirectory 'DefaultEngine.ini')
        $null = [IO.Directory]::CreateDirectory($UserDirectory)
        $RuntimeDirectory = Join-Path $CaseDirectory 'Binaries/Rust/Win64'
        if ((Test-Path -LiteralPath $RuntimeDirectory) -or (Test-Path -LiteralPath $LogPath)) {
            throw 'A new disposable project must have neither a staged runtime nor an existing log.'
        }

        # UE parses its raw command line: quote the value, not the whole -Key=Value switch.
        $Arguments = @(
            '"{0}"' -f $ProjectFile
            '-unattended -nullrhi -nosplash -nop4 -NoLiveCoding -NoCompile -NoCompileEditor -NoHotReload -NoHotReloadFromIDE -NoCrashReportClient'
            '-ddc=RurealIsolatedDDC -NoZenAutoLaunch -forcelogflush'
            '-userdir="{0}"' -f $UserDirectory
            '-abslog="{0}"' -f $LogPath
            '-ExecCmds="Automation RunTests {0}"' -f $TestPath
            '-TestExit="Automation Test Queue Empty"'
        )
        if ($IsUnloadFixtureCase) {
            $null = [IO.Directory]::CreateDirectory($RuntimeDirectory)
            [IO.File]::Copy($UnloadFixtureDll, (Join-Path $RuntimeDirectory $UnloadLibraryName))
            @{
                schemaVersion = 2
                name = $UnloadModuleName
                library = $UnloadLibraryName
                unloadable = $true
                dependencies = @()
                identity = @{ configuration = 'Development'; targetType = 'Editor' }
            } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $RuntimeDirectory "$UnloadModuleName.Development.Editor.RurealLoad.json")
            $Arguments += '-RurealScriptModuleUnloadFixture'
        } elseif ($IsFrameCase) {
            $Arguments += '-RurealOwnedFrameShutdownFixture'
        } else {
            # Load the standalone DLL from the case directory, never from a project runtime.
            $LocalFixtureDll = Join-Path $CaseDirectory ([IO.Path]::GetFileName($FixtureDll))
            [IO.File]::Copy($FixtureDll, $LocalFixtureDll)
            $Arguments += '-RurealOwnedClassQueueFixture'
            $Arguments += '-RurealRequiredTypedBindDll="{0}"' -f $LocalFixtureDll
        }
        $StartInfo = [Diagnostics.ProcessStartInfo]::new($EditorExecutable, ($Arguments -join ' '))
        $StartInfo.WorkingDirectory = $CaseDirectory
        $StartInfo.UseShellExecute = $false
        # A fresh project would otherwise launch UBT to validate platform SDKs on startup.
        $StartInfo.Environment['UE_SKIP_UBT_SDK_SETUP'] = '1'
        $Result.arguments = $StartInfo.Arguments
        Write-Host "Running $TestPath"
        $Process = [Diagnostics.Process]::Start($StartInfo)
        $Result.processId = $Process.Id
        if (!$Process.WaitForExit($TimeoutSeconds * 1000)) {
            throw "Editor timed out after $TimeoutSeconds seconds."
        }
        $Result.exitCode = $Process.ExitCode
        if ($Result.exitCode -ne 0) {
            throw "Editor exited with code $($Result.exitCode)."
        }
        Assert-TestSuccess $LogPath $TestPath $IsUnloadCase $IsReloadCase
        if ($IsUnloadCase) {
            $Result.dllUnloadEvidence = 'WindowsLoader'
        }
        if ($IsReloadCase) {
            $Result.dllUnloadEvidence = 'WindowsLoaderSecondShutdown'
            $Result.dllReloadEvidence = 'WindowsLoaderReload'
        }
        $Result.status = 'Passed'
    } catch {
        $Result.error = $_.Exception.Message
    } finally {
        if ($null -ne $Process) {
            try {
                Stop-FixtureProcess $Process
                $Result.exitCode = $Process.ExitCode
            } catch {
                $Result.status = 'Failed'
                $Result.error = "$($Result.error) Process cleanup: $($_.Exception.Message)"
            } finally {
                $Process.Dispose()
            }
        }
        $Result | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $CaseDirectory 'result.json')
    }
    if ($Result.status -eq 'Passed') {
        Write-Host "Passed: $TestPath"
    } else {
        $Failed += $TestPath
        Write-Warning "Failed: $TestPath. $($Result.error) Evidence: $CaseDirectory"
    }
}

if ($Failed.Count -gt 0) {
    throw "$($Failed.Count) isolated Rureal case(s) failed. Evidence: $RunDirectory"
}
