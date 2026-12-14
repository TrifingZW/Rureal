#Requires -Version 7.0
<#
.SYNOPSIS
    Runs the dedicated Win64 headless PIE smoke and validates its lifecycle records.
.DESCRIPTION
    Launches one prebuilt Win64 Development Editor for the project with
    -unattended -NoWrite -ExecCmds="rureal.TestPIE", a new user directory and an
    absolute log. The log must contain the PIE session, the three subsystem
    dispatch records, the actor dispatch summary, the timer release record and
    exactly one pass record, with no failure record.
    See Win64PIESmoke.md for prerequisites and examples.
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory)] [string] $EditorExecutable,
    [Parameter(Mandatory)] [string] $PluginDirectory,
    [Parameter(Mandatory)] [string] $ProjectFile,
    [string] $LogPath,
    [string] $EvidencePath,
    [string] $UserDirectory,
    [ValidateRange(1, 3600)] [int] $TimeoutSeconds = 300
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

function Stop-EditorProcess([Diagnostics.Process] $Process) {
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

function Get-LogMatches([string[]] $Lines, [string] $Pattern) {
    $Regex = [regex]::new($Pattern)
    $Found = [Collections.Generic.List[object]]::new()
    for ($Index = 0; $Index -lt $Lines.Count; ++$Index) {
        $Match = $Regex.Match($Lines[$Index])
        if ($Match.Success) {
            $Found.Add([pscustomobject]@{ LineNumber = $Index + 1; Line = $Lines[$Index]; Match = $Match })
        }
    }
    return @($Found.ToArray())
}

function Add-PieCheck([Collections.Generic.List[object]] $Checks, [string] $Name, [bool] $Passed, [string] $Detail) {
    $Checks.Add([ordered] @{
        name = $Name
        status = if ($Passed) { 'Passed' } else { 'Failed' }
        detail = $Detail
    })
}

function Test-SubsystemDispatch([Collections.Generic.List[object]] $Checks, [object[]] $Records, [string] $Label, [int] $ExpectedBegin) {
    $Owned = @($Records | Where-Object { $_.Match.Groups[1].Value -ceq $Label })
    if ($Owned.Count -ne 2) {
        Add-PieCheck $Checks "$Label dispatch" $false "expected the observe and shutdown records, found $($Owned.Count)."
        return
    }
    $Values = foreach ($Record in $Owned) {
        [pscustomobject] @{
            Id = $Record.Match.Groups[2].Value
            Initialized = [int] $Record.Match.Groups[3].Value
            Begun = [int] $Record.Match.Groups[4].Value
            Deinitialized = [int] $Record.Match.Groups[5].Value
            OutOfOrder = [int] $Record.Match.Groups[6].Value
            LineNumber = $Record.LineNumber
            Line = $Record.Line
        }
    }
    $Values = @($Values)
    $Observed = $Values[0]
    $Shutdown = $Values[1]
    $Passed = $Observed.Id -ceq $Shutdown.Id -and $Observed.Id -cne '0' -and
        $Observed.Initialized -eq 1 -and $Shutdown.Initialized -eq 1 -and
        $Observed.Begun -eq $ExpectedBegin -and $Shutdown.Begun -eq $ExpectedBegin -and
        $Observed.Deinitialized -eq 0 -and $Shutdown.Deinitialized -eq 1 -and
        $Observed.OutOfOrder -eq 0 -and $Shutdown.OutOfOrder -eq 0
    $Detail = "id=$($Shutdown.Id) expected initialize=1 begin=$ExpectedBegin deinitialize=1 outOfOrder=0 for both records; observe: $($Observed.Line.TrimEnd()) | shutdown: $($Shutdown.Line.TrimEnd())"
    Add-PieCheck $Checks "$Label dispatch" $Passed $Detail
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
$EngineDirectory = $EditorFile.Directory.Parent.Parent.FullName
$EngineVersionPath = Get-RegularFile (Join-Path $EngineDirectory 'Build/Build.version')
$EngineVersion = Get-Content -LiteralPath $EngineVersionPath -Raw | ConvertFrom-Json -AsHashtable
if ($EngineVersion.MajorVersion -ne 5 -or $EngineVersion.MinorVersion -ne 8 -or $EngineVersion.PatchVersion -ne 4) {
    throw "This runner certifies Unreal Engine 5.8.4 only. Found $($EngineVersion.MajorVersion).$($EngineVersion.MinorVersion).$($EngineVersion.PatchVersion)."
}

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
$PluginFiles = @($PluginManifestPath, $PluginDescriptor)
foreach ($Module in 'Rureal', 'RurealBinds', 'RurealAsyncBlueprint', 'RurealEditor', 'RurealUtilities') {
    $Name = "UnrealEditor-$Module.dll"
    if ($PluginManifest.Modules[$Module] -cne $Name) {
        throw "Expected $Name in $PluginManifestPath. Supply a regular Development Editor build, not a hot reload."
    }
    $PluginFiles += Get-RegularFile (Join-Path $PluginWin64 $Name)
}

$ProjectFile = Get-RegularFile $ProjectFile
if ([IO.Path]::GetExtension($ProjectFile) -cne '.uproject') {
    throw 'ProjectFile must be the existing RurealExample.uproject file.'
}
$ProjectDirectory = [IO.Path]::GetDirectoryName($ProjectFile)
$ProjectPlugin = Get-Item -LiteralPath (Join-Path $ProjectDirectory 'Plugins/Rureal') -Force
if ($ProjectPlugin -isnot [IO.DirectoryInfo] -or
    ![string]::Equals($ProjectPlugin.FullName, $Plugin.FullName, [StringComparison]::OrdinalIgnoreCase)) {
    throw "PluginDirectory must be the plugin this project loads: $($ProjectPlugin.FullName)"
}

if ($LogPath -and ![IO.Path]::IsPathRooted($LogPath)) {
    throw 'LogPath must be absolute.'
}
if ($EvidencePath -and ![IO.Path]::IsPathRooted($EvidencePath)) {
    throw 'EvidencePath must be absolute.'
}
if (!$LogPath) {
    $LogPath = Join-Path $ProjectDirectory ('Saved/Logs/RurealPIESmoke-{0}-{1}.log' -f
        [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss'), [guid]::NewGuid().ToString('N').Substring(0, 8))
}
$LogPath = [IO.Path]::GetFullPath($LogPath)
if (Test-Path -LiteralPath $LogPath) {
    throw "LogPath must be a new file; the existing log cannot certify this run: $LogPath"
}
$null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($LogPath))
if (!$EvidencePath) {
    $EvidencePath = "$LogPath.evidence.json"
}
$EvidencePath = [IO.Path]::GetFullPath($EvidencePath)
if ($EvidencePath -ceq $LogPath) {
    throw 'EvidencePath must differ from LogPath.'
}
$null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($EvidencePath))

if ($UserDirectory) {
    $UserDirectory = [IO.Path]::GetFullPath($UserDirectory)
    if (Test-Path -LiteralPath $UserDirectory) {
        if ((Get-ChildItem -LiteralPath $UserDirectory -Force | Measure-Object).Count -ne 0) {
            throw "UserDirectory must be new or empty: $UserDirectory"
        }
    } else {
        $null = [IO.Directory]::CreateDirectory($UserDirectory)
    }
} else {
    $TempDirectory = [IO.Path]::GetTempPath()
    for ($Parent = [IO.DirectoryInfo]::new($TempDirectory); $null -ne $Parent; $Parent = $Parent.Parent) {
        Assert-NoReparsePoint $Parent
    }
    $UserDirectory = Join-Path $TempDirectory ('RP-' + [guid]::NewGuid().ToString('N'))
    $null = [IO.Directory]::CreateDirectory($UserDirectory)
}

# UE parses its raw command line: quote each value, not the whole -Key=Value switch.
$Arguments = @(
    '"{0}"' -f $ProjectFile
    '-unattended -NoWrite -nop4 -nosplash -nullrhi -NoCrashReportClient -forcelogflush'
    '-userdir="{0}"' -f $UserDirectory
    '-abslog="{0}"' -f $LogPath
    '-ExecCmds="rureal.TestPIE"'
)

$Checks = [Collections.Generic.List[object]]::new()
$KeyLines = [Collections.Generic.List[object]]::new()
$Result = [ordered] @{
    target = 'Win64 / Unreal Engine 5.8.4 Development Editor'
    status = 'Failed'
    project = $ProjectFile
    plugin = $Plugin.FullName
    pluginManifest = $PluginManifestPath
    pluginFiles = $PluginFiles
    pluginBuildId = $PluginManifest.BuildId
    editor = $EditorExecutable
    editorManifest = $EditorManifestPath
    editorBuildId = $EditorManifest.BuildId
    engineVersion = "$($EngineVersion.MajorVersion).$($EngineVersion.MinorVersion).$($EngineVersion.PatchVersion)"
    userDirectory = $UserDirectory
    log = $LogPath
    evidence = $EvidencePath
    timeoutSeconds = $TimeoutSeconds
    arguments = $null
    processId = $null
    exitCode = $null
    checks = $Checks
    keyLines = $KeyLines
    error = $null
}
$Process = $null
$Started = $false
try {
    $StartInfo = [Diagnostics.ProcessStartInfo]::new($EditorExecutable, ($Arguments -join ' '))
    $StartInfo.WorkingDirectory = $ProjectDirectory
    $StartInfo.UseShellExecute = $false
    # Prebuilt inputs: a project launch would otherwise start UBT to validate platform SDKs.
    $StartInfo.Environment['UE_SKIP_UBT_SDK_SETUP'] = '1'
    $Result.arguments = $StartInfo.Arguments
    Write-Host "Running rureal.TestPIE"
    Write-Host "Log: $LogPath"
    $Process = [Diagnostics.Process]::Start($StartInfo)
    $Started = $true
    $Result.processId = $Process.Id
    if (!$Process.WaitForExit($TimeoutSeconds * 1000)) {
        throw "Editor timed out after $TimeoutSeconds seconds."
    }
    $Result.exitCode = $Process.ExitCode
    if ($Result.exitCode -ne 0) {
        throw "Editor exited with code $($Result.exitCode)."
    }

    $LogFile = Get-RegularFile $LogPath
    $Lines = [IO.File]::ReadAllLines($LogFile)
    $Content = [IO.File]::ReadAllText($LogFile)
    $RecordPrefix = '^(?:\[[^\]]*\]\s*)*LogRurealEditor: (?:[A-Za-z]+: )?'

    $Instances = Get-LogMatches $Lines ($RecordPrefix + 'PIE smoke: PIE instance=(\d+) world=(\S+)\.$')
    $Dispatches = Get-LogMatches $Lines ($RecordPrefix + 'PIE smoke: (World|GameInstance|LocalPlayer) id=(\d+) initialize=(-?\d+) begin=(-?\d+) deinitialize=(-?\d+) outOfOrder=(\d+)\.$')
    $Summaries = Get-LogMatches $Lines ($RecordPrefix + 'PIE smoke: instances=(\d+) beginPlay=(\d+) tick=(\d+)\.$')
    $Timers = Get-LogMatches $Lines ($RecordPrefix + 'PIE smoke: timer fired=(\d+) released=(\d+) cancel=(\d+) unregistered=(\d+)\.$')
    $Passes = Get-LogMatches $Lines ($RecordPrefix + 'PIE smoke: PASSED\.$')
    $Failures = Get-LogMatches $Lines ($RecordPrefix + 'PIE smoke: FAILED \(.+\)\.$')

    foreach ($Group in @(
        @{ Name = 'PIE instance'; Records = $Instances }
        @{ Name = 'World dispatch'; Records = @($Dispatches | Where-Object { $_.Match.Groups[1].Value -ceq 'World' }) }
        @{ Name = 'GameInstance dispatch'; Records = @($Dispatches | Where-Object { $_.Match.Groups[1].Value -ceq 'GameInstance' }) }
        @{ Name = 'LocalPlayer dispatch'; Records = @($Dispatches | Where-Object { $_.Match.Groups[1].Value -ceq 'LocalPlayer' }) }
        @{ Name = 'dispatch summary'; Records = $Summaries }
        @{ Name = 'timer release'; Records = $Timers }
        @{ Name = 'pass record'; Records = $Passes }
        @{ Name = 'failure record'; Records = $Failures }
    )) {
        foreach ($Record in $Group.Records) {
            $KeyLines.Add([ordered] @{ check = $Group.Name; line = $Record.LineNumber; text = $Record.Line.TrimEnd() })
        }
    }

    Add-PieCheck $Checks 'PIE instance' ($Instances.Count -eq 1 -and [int] $Instances[0].Match.Groups[1].Value -eq 0 -and
        $Instances[0].Match.Groups[2].Value -like '*UEDPIE_0_*') 'exactly one standalone PIE record at instance 0'
    Test-SubsystemDispatch $Checks $Dispatches 'World' 1
    Test-SubsystemDispatch $Checks $Dispatches 'GameInstance' 0
    Test-SubsystemDispatch $Checks $Dispatches 'LocalPlayer' 0

    if ($Summaries.Count -eq 1) {
        $InstanceCount = [int] $Summaries[0].Match.Groups[1].Value
        $BeginPlay = [int] $Summaries[0].Match.Groups[2].Value
        $Tick = [int] $Summaries[0].Match.Groups[3].Value
        Add-PieCheck $Checks 'actor dispatch summary' ($InstanceCount -eq 1 -and $BeginPlay -gt 0 -and $Tick -gt 0) `
            "instances=$InstanceCount beginPlay=$BeginPlay tick=$Tick (require instances=1, beginPlay>0, tick>0)"
    } else {
        Add-PieCheck $Checks 'actor dispatch summary' $false "expected exactly one summary record, found $($Summaries.Count)."
    }

    if ($Timers.Count -eq 1) {
        $Fired = [int] $Timers[0].Match.Groups[1].Value
        $Released = [int] $Timers[0].Match.Groups[2].Value
        $Canceled = [int] $Timers[0].Match.Groups[3].Value
        $Unregistered = [int] $Timers[0].Match.Groups[4].Value
        Add-PieCheck $Checks 'timer release' ($Fired -eq 0 -and $Released -eq 1 -and $Canceled -eq 1 -and $Unregistered -eq 1) `
            "fired=$Fired released=$Released cancel=$Canceled unregistered=$Unregistered"
    } else {
        Add-PieCheck $Checks 'timer release' $false "expected exactly one timer record, found $($Timers.Count)."
    }

    Add-PieCheck $Checks 'pass record' ($Passes.Count -eq 1) "expected exactly one PIE smoke pass record, found $($Passes.Count)."
    Add-PieCheck $Checks 'no failure output' ($Failures.Count -eq 0 -and !$Content.Contains('Assertion failed') -and !$Content.Contains('=>')) `
        "FAILED=$($Failures.Count) assertionFailed=$($Content.Contains('Assertion failed')) arrow=$($Content.Contains('=>'))"

    $Ordered = $Instances.Count -eq 1 -and $Summaries.Count -eq 1 -and $Timers.Count -eq 1 -and $Passes.Count -eq 1 -and
        $Dispatches.Count -eq 6
    if ($Ordered) {
        $FirstDispatch = ($Dispatches | Measure-Object -Property LineNumber -Minimum).Minimum
        $LastDispatch = ($Dispatches | Measure-Object -Property LineNumber -Maximum).Maximum
        # Lifecycle logs observe records before the summary and shutdown records after it.
        $Ordered = $Instances[0].LineNumber -lt $FirstDispatch
        $Ordered = $Ordered -and $Summaries[0].LineNumber -lt $LastDispatch
        $Ordered = $Ordered -and $LastDispatch -lt $Timers[0].LineNumber
        $Ordered = $Ordered -and $Timers[0].LineNumber -lt $Passes[0].LineNumber
    }
    Add-PieCheck $Checks 'record order' $Ordered 'instance < first dispatch < summary < last dispatch < timer < pass'

    if (@($Checks | Where-Object { $_.status -ne 'Passed' }).Count -gt 0) {
        throw "PIE smoke failed $((@($Checks | Where-Object { $_.status -ne 'Passed' })).Count) log gate(s). See $LogPath"
    }
    $Result.status = 'Passed'
} catch {
    $Result.error = $_.Exception.Message
} finally {
    if ($null -ne $Process) {
        try {
            Stop-EditorProcess $Process
            $Result.exitCode = $Process.ExitCode
        } catch {
            $Result.status = 'Failed'
            $Result.error = "$($Result.error) Process cleanup: $($_.Exception.Message)"
        } finally {
            $Process.Dispose()
        }
    }
    $Result | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $EvidencePath
    Write-Host "Evidence: $EvidencePath"
    if ($Started) {
        Write-Host "Process exit code: $($Result.exitCode)"
    }
}

if ($Result.status -ne 'Passed') {
    throw "PIE smoke evidence is not a pass: $($Result.error). Log: $LogPath"
}
Write-Host "Passed: rureal.TestPIE. Log: $LogPath"
