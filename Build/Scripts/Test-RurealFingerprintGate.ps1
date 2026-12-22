#requires -Version 7.0
# Real-host DLL fingerprint gate regression. Stages each standalone fingerprint
# fixture with `xtask stage --temporary-fixture`, cold-starts UnrealEditor-Cmd
# with the Rureal.InteropBitfields smoke test, verifies the gate outcome, cleans
# up the staged fixture, verifies target receipts are unchanged, and finally
# runs a no-fixture cold start.
param(
    [string]$Project = '',
    [string]$Editor = '',
    [string]$Engine = '',
    [string]$Target = 'RurealExampleEditor',
    [string]$Configuration = 'Development',
    [string]$Platform = 'Win64',
    [string]$Architecture = 'x86_64',
    [string]$SmokeFilter = 'Rureal.InteropBitfields',
    [string]$LogDir = '',
    [string]$MarkerDir = '',
    [string]$RunId = '',
    [ValidateRange(1, 3600)][int]$TimeoutSeconds = 300
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# Native exit codes are checked explicitly so failures get gate-specific messages.
$PSNativeCommandUseErrorActionPreference = $false

function Assert-Condition {
    param(
        [Parameter(Position = 0, Mandatory)][bool]$Condition,
        [Parameter(Position = 1, Mandatory)][string]$Message
    )
    if (-not $Condition) {
        throw $Message
    }
}

function Get-Sha256Lower {
    param([Parameter(Mandatory)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "File not found for SHA256: $Path"
    }
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Read-RequiredText {
    param([Parameter(Mandatory)][string]$Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "File not found: $Path"
    }
    return Get-Content -LiteralPath $Path -Raw
}

function Get-FirstMatchingLineNumber {
    param(
        [Parameter(Mandatory)][string]$Text,
        [Parameter(Mandatory)][string]$Pattern
    )
    $lines = $Text -split "`r?`n"
    for ($index = 0; $index -lt $lines.Count; $index++) {
        if ($lines[$index] -match $Pattern) {
            return $index + 1
        }
    }
    return $null
}

function Assert-LogPattern {
    param(
        [Parameter(Mandatory)][string]$Text,
        [Parameter(Mandatory)][string]$Pattern,
        [Parameter(Mandatory)][string]$Description
    )
    if (-not [regex]::IsMatch($Text, $Pattern)) {
        throw "Missing expected $Description (pattern: $Pattern)."
    }
}

$PluginRoot = [System.IO.Path]::GetFullPath(
    [System.IO.Path]::Combine($PSScriptRoot, '..', '..'))
$PluginRust = [System.IO.Path]::Combine($PluginRoot, 'Rust')
if ([string]::IsNullOrWhiteSpace($Project)) {
    $Project = [System.IO.Path]::GetFullPath(
        [System.IO.Path]::Combine($PluginRoot, '..', '..', 'RurealExample.uproject'))
}
if (-not (Test-Path -LiteralPath $Project -PathType Leaf)) {
    throw "Project not found: $Project"
}
$Project = (Resolve-Path -LiteralPath $Project).ProviderPath
$ProjectDir = [System.IO.Path]::GetDirectoryName($Project)

if (-not [string]::IsNullOrWhiteSpace($Editor)) {
    if (-not (Test-Path -LiteralPath $Editor -PathType Leaf)) {
        throw "UnrealEditor-Cmd not found: $Editor"
    }
    $Editor = (Resolve-Path -LiteralPath $Editor).ProviderPath
}
elseif (-not [string]::IsNullOrWhiteSpace($Engine)) {
    $EngineRoot = [System.IO.Path]::GetFullPath($Engine)
    $Candidates = @(
        [System.IO.Path]::Combine($EngineRoot, 'Engine', 'Binaries', 'Win64', 'UnrealEditor-Cmd.exe'),
        [System.IO.Path]::Combine($EngineRoot, 'Binaries', 'Win64', 'UnrealEditor-Cmd.exe')
    )
    $ResolvedEditor = $Candidates | Where-Object {
        Test-Path -LiteralPath $_ -PathType Leaf
    } | Select-Object -First 1
    if ([string]::IsNullOrWhiteSpace([string]$ResolvedEditor)) {
        throw "UnrealEditor-Cmd.exe not found under -Engine '$EngineRoot'."
    }
    $Editor = [System.IO.Path]::GetFullPath($ResolvedEditor)
}
else {
    $Descriptor = Get-Content -LiteralPath $Project -Raw | ConvertFrom-Json -AsHashtable
    $Association = [string]$Descriptor['EngineAssociation']
    if ([string]::IsNullOrWhiteSpace($Association)) {
        throw "EngineAssociation is missing in $Project; pass -Editor or -Engine explicitly."
    }

    $RegisteredBuilds = Get-Item -LiteralPath 'HKCU:\Software\Epic Games\Unreal Engine\Builds' -ErrorAction SilentlyContinue
    $EngineRoot = if ($null -ne $RegisteredBuilds) { [string]$RegisteredBuilds.GetValue($Association) } else { '' }
    if ([string]::IsNullOrWhiteSpace($EngineRoot)) {
        $LauncherBuild = Get-Item -LiteralPath "HKLM:\SOFTWARE\EpicGames\Unreal Engine\$Association" -ErrorAction SilentlyContinue
        if ($null -ne $LauncherBuild) {
            $EngineRoot = [string]$LauncherBuild.GetValue('InstalledDirectory')
        }
    }
    if ([string]::IsNullOrWhiteSpace($EngineRoot)) {
        throw "EngineAssociation '$Association' is not registered; pass -Editor or -Engine explicitly."
    }
    $Editor = [System.IO.Path]::Combine($EngineRoot, 'Engine', 'Binaries', 'Win64', 'UnrealEditor-Cmd.exe')
}
if (-not (Test-Path -LiteralPath $Editor -PathType Leaf)) {
    throw "UnrealEditor-Cmd not found: $Editor"
}
$Editor = (Resolve-Path -LiteralPath $Editor).ProviderPath

if ([string]::IsNullOrWhiteSpace($LogDir)) {
    $LogDir = [System.IO.Path]::Combine($ProjectDir, 'Saved', 'Logs')
}
$LogDir = [System.IO.Path]::GetFullPath($LogDir)
if (-not (Test-Path -LiteralPath $LogDir -PathType Container)) {
    [void][System.IO.Directory]::CreateDirectory($LogDir)
}
if ([string]::IsNullOrWhiteSpace($RunId)) {
    $RunId = Get-Date -Format 'yyyyMMdd-HHmmss'
}
Assert-Condition ($RunId -match '^[A-Za-z0-9._-]+$') "RunId contains unsupported characters: $RunId"

if ([string]::IsNullOrWhiteSpace($MarkerDir)) {
    $MarkerDir = [System.IO.Path]::Combine($LogDir, "FingerprintGate-markers-$RunId")
}
$MarkerDir = [System.IO.Path]::GetFullPath($MarkerDir)

$Prefix = "FingerprintGate-$RunId"
$SummaryLogPath = [System.IO.Path]::Combine($LogDir, "$Prefix-summary.log")
$ReceiptPath = [System.IO.Path]::Combine($LogDir, "$Prefix-receipt.json")
if ((Test-Path -LiteralPath $SummaryLogPath) -or (Test-Path -LiteralPath $ReceiptPath)) {
    throw "RunId '$RunId' already has a summary or receipt in '$LogDir'; choose a new -RunId."
}
[System.IO.File]::WriteAllText($SummaryLogPath, '', [System.Text.UTF8Encoding]::new($false))
$script:SummaryLogPath = $SummaryLogPath

function Write-GateLine {
    param([Parameter(Mandatory)][string]$Text)
    Write-Output $Text
    [System.IO.File]::AppendAllText(
        $script:SummaryLogPath,
        $Text + [Environment]::NewLine,
        [System.Text.UTF8Encoding]::new($false))
}

function Invoke-StageFixture {
    param(
        [Parameter(Mandatory)][string]$ManifestPath,
        [Parameter(Mandatory)][string]$ModuleName,
        [Parameter(Mandatory)][string]$StageLogPath
    )
    Assert-Condition (Test-Path -LiteralPath $ManifestPath -PathType Leaf) "Fixture manifest not found: $ManifestPath"
    if (Test-Path -LiteralPath $StageLogPath -PathType Leaf) {
        Remove-Item -LiteralPath $StageLogPath -Force
    }
    $CargoArgs = @(
        'xtask', 'stage',
        '--manifest', $ManifestPath,
        '--project', $Project,
        '--target', $Target,
        '--target-type', 'Editor',
        '--configuration', $Configuration,
        '--platform', $Platform,
        '--architecture', $Architecture,
        '--ubt-metadata', $Metadata,
        '--versioned', '--offline', '--temporary-fixture'
    )
    Push-Location -LiteralPath $PluginRust
    try {
        & cargo @CargoArgs *> $StageLogPath
        $StageExit = $LASTEXITCODE
    }
    finally {
        Pop-Location
    }
    if ($StageExit -ne 0) {
        $Tail = if (Test-Path -LiteralPath $StageLogPath -PathType Leaf) {
            (Get-Content -LiteralPath $StageLogPath -Tail 20) -join [Environment]::NewLine
        }
        else { '' }
        throw "xtask stage failed (exit $StageExit) for $ModuleName. Log: $StageLogPath`n$Tail"
    }
    $ManifestPathStaged = [System.IO.Path]::Combine(
        $BinariesRust, "$ModuleName.$Configuration.Editor.RurealLoad.json")
    Assert-Condition (Test-Path -LiteralPath $ManifestPathStaged -PathType Leaf) `
        "Staged manifest not found after xtask stage: $ManifestPathStaged"
    $Manifest = Get-Content -LiteralPath $ManifestPathStaged -Raw | ConvertFrom-Json
    $LibraryName = [string]$Manifest.library
    Assert-Condition (-not [string]::IsNullOrWhiteSpace($LibraryName)) `
        "Staged manifest has no library field: $ManifestPathStaged"
    $LibraryPath = [System.IO.Path]::Combine($BinariesRust, $LibraryName)
    Assert-Condition (Test-Path -LiteralPath $LibraryPath -PathType Leaf) `
        "Staged library not found: $LibraryPath"
    return [pscustomobject]@{
        Manifest = $ManifestPathStaged
        Library = $LibraryPath
        StageLog = $StageLogPath
    }
}

function Remove-StagedFixture {
    param([Parameter(Mandatory)][string]$ModuleName)
    $Removed = [System.Collections.Generic.List[string]]::new()
    $ManifestPath = [System.IO.Path]::Combine(
        $BinariesRust, "$ModuleName.$Configuration.Editor.RurealLoad.json")
    if (Test-Path -LiteralPath $ManifestPath -PathType Leaf) {
        try {
            $Manifest = Get-Content -LiteralPath $ManifestPath -Raw | ConvertFrom-Json
            $Library = [string]$Manifest.library
            if (-not [string]::IsNullOrWhiteSpace($Library)) {
                if ([System.IO.Path]::GetFileName($Library) -ne $Library -or
                    $Library.IndexOfAny([System.IO.Path]::GetInvalidFileNameChars()) -ge 0) {
                    throw "Unexpected library field '$Library'."
                }
                $LibraryPath = [System.IO.Path]::Combine($BinariesRust, $Library)
                if (Test-Path -LiteralPath $LibraryPath -PathType Leaf) {
                    Remove-Item -LiteralPath $LibraryPath -Force
                    $Removed.Add($LibraryPath)
                }
            }
        }
        catch {
            Write-Warning "Could not parse fixture manifest for cleanup: $ManifestPath ($($_.Exception.Message))"
        }
        Remove-Item -LiteralPath $ManifestPath -Force
        $Removed.Add($ManifestPath)
    }
    return $Removed.ToArray()
}

function Remove-AllFingerprintArtifacts {
    $Removed = [System.Collections.Generic.List[string]]::new()
    if (-not (Test-Path -LiteralPath $BinariesRust -PathType Container)) {
        return @()
    }
    $Entries = @(Get-ChildItem -LiteralPath $BinariesRust -Force |
        Where-Object { $_.Name -like 'rureal_fingerprint_*' })
    foreach ($Entry in $Entries) {
        if ($Entry.PSIsContainer) {
            Remove-Item -LiteralPath $Entry.FullName -Recurse -Force
        }
        else {
            Remove-Item -LiteralPath $Entry.FullName -Force
        }
        $Removed.Add($Entry.FullName)
    }
    return $Removed.ToArray()
}

function Invoke-ColdStart {
    param(
        [Parameter(Mandatory)][string]$Label,
        [Parameter(Mandatory)][string]$LogPath,
        [Parameter(Mandatory)][string]$ConsoleLogPath,
        [Parameter(Mandatory)][string]$VariantMarkerDir
    )
    $StartInfo = [System.Diagnostics.ProcessStartInfo]::new()
    $StartInfo.FileName = $Editor
    $StartInfo.WorkingDirectory = $ProjectDir
    $StartInfo.UseShellExecute = $false
    $StartInfo.RedirectStandardOutput = $true
    $StartInfo.RedirectStandardError = $true
    $StartInfo.CreateNoWindow = $true
    $StartInfo.Environment['RUREAL_FINGERPRINT_MARKER_DIR'] = $VariantMarkerDir

    $Arguments = @(
        $Project,
        "-ExecCmds=Automation RunTests $SmokeFilter;quit",
        '-unattended',
        '-nullrhi',
        '-nosplash',
        '-nosound',
        '-NoCrashDialog',
        '-NoSaveConfig',
        '-NoLiveCoding',
        '-NoP4',
        '-NoEpicPortal',
        '-NoAnalytics',
        '-NoSendAnalytics',
        '-NoEOS',
        '-NoSteam',
        '-NoHttp',
        '-http=Null',
        '-DDC=NoShared',
        '-DisablePlugins=UdpMessaging,TcpMessaging,OnlineSubsystemEOS,EOSShared',
        '-log',
        "-abslog=$LogPath"
    )
    foreach ($Argument in $Arguments) {
        [void]$StartInfo.ArgumentList.Add($Argument)
    }

    $Process = [System.Diagnostics.Process]::new()
    $Process.StartInfo = $StartInfo
    try {
        if (-not $Process.Start()) {
            throw "Failed to start UnrealEditor-Cmd for $Label."
        }
        $StdoutTask = $Process.StandardOutput.ReadToEndAsync()
        $StderrTask = $Process.StandardError.ReadToEndAsync()
        if (-not $Process.WaitForExit($TimeoutSeconds * 1000)) {
            try { $Process.Kill($true) } catch { try { $Process.Kill() } catch { } }
            throw "UnrealEditor-Cmd timed out after $TimeoutSeconds s for $Label (log: $LogPath)."
        }
        $Process.WaitForExit()
        $Stdout = $StdoutTask.GetAwaiter().GetResult()
        $Stderr = $StderrTask.GetAwaiter().GetResult()
        $ConsoleText = $Stdout
        if (-not [string]::IsNullOrEmpty($Stderr)) {
            if (-not [string]::IsNullOrEmpty($ConsoleText) -and
                -not $ConsoleText.EndsWith("`n") -and -not $ConsoleText.EndsWith("`r")) {
                $ConsoleText += [Environment]::NewLine
            }
            $ConsoleText += $Stderr
        }
        [System.IO.File]::WriteAllText(
            $ConsoleLogPath, $ConsoleText, [System.Text.UTF8Encoding]::new($false))
        return $Process.ExitCode
    }
    finally {
        $Process.Dispose()
    }
}

function Assert-VariantRun {
    param(
        [Parameter(Mandatory)][string]$Key,
        [Parameter(Mandatory)][string]$ModuleName,
        [Parameter(Mandatory)][string]$Expectation,
        [Parameter(Mandatory)][string]$LogPath,
        [Parameter(Mandatory)][string]$ConsoleLogPath,
        [Parameter(Mandatory)][int]$ExitCode,
        [Parameter(Mandatory)][string]$VariantMarkerDir
    )
    Assert-Condition ($ExitCode -eq 0) `
        "Variant '$Key': UnrealEditor-Cmd exit code $ExitCode (expected 0); log: $LogPath"
    $LogText = Read-RequiredText -Path $LogPath
    Assert-Condition (-not [string]::IsNullOrWhiteSpace($LogText)) `
        "Variant '$Key': UE log is empty: $LogPath"
    $ConsoleText = if (Test-Path -LiteralPath $ConsoleLogPath -PathType Leaf) {
        Get-Content -LiteralPath $ConsoleLogPath -Raw
    }
    else { '' }

    $MyModulePattern = 'Rureal module loaded: my-module \('
    $FixtureLoadedPattern = 'Rureal module loaded: ' + [regex]::Escape($ModuleName) + ' \('
    $SuccessPattern = 'Test Completed\. Result=\{Success\} Name=\{InteropBitfields\} Path=\{Rureal\.InteropBitfields\}'
    Assert-LogPattern -Text $LogText -Pattern $MyModulePattern -Description 'my-module load line'
    Assert-LogPattern -Text $LogText -Pattern $SuccessPattern -Description 'Rureal.InteropBitfields Success result'
    Assert-Condition (-not [regex]::IsMatch($LogText, 'Test Completed\. Result=\{Fail\}')) `
        "Variant '$Key': automation test failure present in log: $LogPath"
    Assert-LogPattern -Text $LogText -Pattern '\*\*\*\* TEST COMPLETE\. EXIT CODE: 0 \*\*\*\*' `
        -Description 'TEST COMPLETE exit code 0 marker'

    $CountMatch = [regex]::Match($LogText, 'Rureal runtime initialized: (\d+) module\(s\) loaded')
    Assert-Condition ($CountMatch.Success) "Variant '$Key': module count line not found."
    $ModulesLoaded = [int]$CountMatch.Groups[1].Value
    $ExpectedModules = if ($Expectation -eq 'match') { 2 } else { 1 }
    Assert-Condition ($ModulesLoaded -eq $ExpectedModules) `
        "Variant '$Key': expected $ExpectedModules module(s) loaded, found $ModulesLoaded."

    $MarkerFile = [System.IO.Path]::Combine($VariantMarkerDir, "$ModuleName.entry")
    $MarkerCount = @(Get-ChildItem -LiteralPath $VariantMarkerDir -Force).Count
    $DiagnosticPattern = $null

    if ($Expectation -eq 'match') {
        Assert-LogPattern -Text $LogText -Pattern $FixtureLoadedPattern `
            -Description "match fixture '$ModuleName' load line"
        Assert-Condition (-not [regex]::IsMatch(
            $LogText, "LogRureal: Error: Rureal module '" + [regex]::Escape($ModuleName) + "'")) `
            "Variant '$Key': unexpected fingerprint rejection diagnostic."
        Assert-Condition (-not [regex]::IsMatch(
            $LogText, 'Rureal startup completed with rejected module declarations')) `
            "Variant '$Key': startup reported rejected module declarations."
        Assert-Condition (Test-Path -LiteralPath $MarkerFile -PathType Leaf) `
            "Variant '$Key': expected entry marker missing: $MarkerFile"
        $MarkerText = Get-Content -LiteralPath $MarkerFile -Raw
        Assert-Condition ($MarkerText -match 'rureal_entry invoked') `
            "Variant '$Key': marker content does not record entry invocation: $MarkerFile"
        Assert-Condition ($MarkerCount -eq 1) `
            "Variant '$Key': expected exactly one marker in $VariantMarkerDir, found $MarkerCount."
        Assert-Condition ($ConsoleText -match ('RUREAL_FINGERPRINT_ENTRY:' + [regex]::Escape($ModuleName))) `
            "Variant '$Key': entry invocation output not found in console log: $ConsoleLogPath"
    }
    else {
        Assert-Condition (-not [regex]::IsMatch($LogText, $FixtureLoadedPattern)) `
            "Variant '$Key': rejected fixture '$ModuleName' was loaded."
        $DiagnosticPattern = switch ($Expectation) {
            'missing' {
                "LogRureal: Error: Rureal module '" + [regex]::Escape($ModuleName) +
                    "' [^\r\n]*missing export 'rureal_generated_abi_fingerprint'"
            }
            'empty' {
                "LogRureal: Error: Rureal module '" + [regex]::Escape($ModuleName) +
                    "' [^\r\n]*export 'rureal_generated_abi_fingerprint' returned an empty fingerprint"
            }
            'mismatch' {
                "LogRureal: Error: Rureal module '" + [regex]::Escape($ModuleName) +
                    "' [^\r\n]*generated ABI fingerprint mismatch \(host 'sha256:[0-9a-f]{64}', module 'sha256:0{64}'\)"
            }
            default {
                throw "Unsupported variant expectation: $Expectation"
            }
        }
        Assert-LogPattern -Text $LogText -Pattern $DiagnosticPattern `
            -Description 'corresponding fingerprint rejection diagnostic'
        Assert-LogPattern -Text $LogText -Pattern 'Rureal startup completed with rejected module declarations' `
            -Description 'startup rejection diagnostic'
        Assert-Condition (-not (Test-Path -LiteralPath $MarkerFile -PathType Leaf)) `
            "Variant '$Key': entry marker unexpectedly exists: $MarkerFile"
        Assert-Condition ($MarkerCount -eq 0) `
            "Variant '$Key': marker directory not empty: $VariantMarkerDir"
        Assert-Condition (-not ($ConsoleText -match ('RUREAL_FINGERPRINT_ENTRY:' + [regex]::Escape($ModuleName)))) `
            "Variant '$Key': entry invocation output unexpectedly found in console log."
    }

    $MarkerPresent = Test-Path -LiteralPath $MarkerFile -PathType Leaf
    $MarkerContent = if ($MarkerPresent) {
        (Get-Content -LiteralPath $MarkerFile -Raw).Trim()
    }
    else { $null }
    $DiagnosticLine = if ($null -ne $DiagnosticPattern) {
        Get-FirstMatchingLineNumber -Text $LogText -Pattern $DiagnosticPattern
    }
    else { $null }
    $MyModuleLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern $MyModulePattern
    $FixtureLoadedLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern $FixtureLoadedPattern
    $ModuleCountLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern 'Rureal runtime initialized: \d+ module\(s\) loaded'
    $SuccessLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern $SuccessPattern
    $ExitCodeLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern '\*\*\*\* TEST COMPLETE\. EXIT CODE: 0 \*\*\*\*'
    $ConditionFailedCount = ([regex]::Matches($LogText, 'Condition failed')).Count
    $LogFabEosErrorCount = ([regex]::Matches($LogText, 'LogFab: Error: EOS is not initialized\.')).Count
    return [ordered]@{
        key = $Key
        module = $ModuleName
        expectation = $Expectation
        exitCode = $ExitCode
        modulesLoaded = $ModulesLoaded
        expectedModules = $ExpectedModules
        interopBitfieldsSuccess = $true
        myModuleLoaded = $true
        fixtureLoaded = ($Expectation -eq 'match')
        markerPath = $MarkerFile
        markerPresent = $MarkerPresent
        markerContent = $MarkerContent
        diagnosticMatched = [bool]$DiagnosticPattern
        diagnosticLine = $DiagnosticLine
        myModuleLine = $MyModuleLine
        fixtureLoadedLine = $FixtureLoadedLine
        moduleCountLine = $ModuleCountLine
        successLine = $SuccessLine
        exitCodeLine = $ExitCodeLine
        conditionFailedCount = $ConditionFailedCount
        logFabEosErrorCount = $LogFabEosErrorCount
        log = $LogPath
        consoleLog = $ConsoleLogPath
    }
}

function Assert-NoFixturesRun {
    param(
        [Parameter(Mandatory)][string]$LogPath,
        [Parameter(Mandatory)][string]$ConsoleLogPath,
        [Parameter(Mandatory)][int]$ExitCode,
        [Parameter(Mandatory)][string]$VariantMarkerDir
    )
    Assert-Condition ($ExitCode -eq 0) `
        "No-fixtures: UnrealEditor-Cmd exit code $ExitCode (expected 0); log: $LogPath"
    $LogText = Read-RequiredText -Path $LogPath
    Assert-Condition (-not [string]::IsNullOrWhiteSpace($LogText)) `
        "No-fixtures: UE log is empty: $LogPath"
    $ConsoleText = if (Test-Path -LiteralPath $ConsoleLogPath -PathType Leaf) {
        Get-Content -LiteralPath $ConsoleLogPath -Raw
    }
    else { '' }

    $MyModulePattern = 'Rureal module loaded: my-module \('
    $SuccessPattern = 'Test Completed\. Result=\{Success\} Name=\{InteropBitfields\} Path=\{Rureal\.InteropBitfields\}'
    Assert-LogPattern -Text $LogText -Pattern $MyModulePattern -Description 'my-module load line'
    Assert-LogPattern -Text $LogText -Pattern $SuccessPattern -Description 'Rureal.InteropBitfields Success result'
    Assert-Condition (-not [regex]::IsMatch($LogText, 'Test Completed\. Result=\{Fail\}')) `
        "No-fixtures: automation test failure present in log: $LogPath"
    Assert-LogPattern -Text $LogText -Pattern '\*\*\*\* TEST COMPLETE\. EXIT CODE: 0 \*\*\*\*' `
        -Description 'TEST COMPLETE exit code 0 marker'

    $CountMatch = [regex]::Match($LogText, 'Rureal runtime initialized: (\d+) module\(s\) loaded')
    Assert-Condition ($CountMatch.Success) "No-fixtures: module count line not found."
    $ModulesLoaded = [int]$CountMatch.Groups[1].Value
    Assert-Condition ($ModulesLoaded -eq 1) `
        "No-fixtures: expected 1 module loaded, found $ModulesLoaded."
    $LoadedModules = @([regex]::Matches($LogText, 'Rureal module loaded: ([^\s]+) \(') |
        ForEach-Object { $_.Groups[1].Value })
    Assert-Condition ($LoadedModules.Count -eq 1 -and $LoadedModules[0] -eq 'my-module') `
        ("No-fixtures: expected only my-module loaded, found: " + ($LoadedModules -join ', '))
    Assert-Condition (-not [regex]::IsMatch($LogText, 'rureal_fingerprint_')) `
        "No-fixtures: fingerprint fixture reference unexpectedly present in log."
    Assert-Condition (-not [regex]::IsMatch($LogText, 'Rureal startup completed with rejected module declarations')) `
        "No-fixtures: startup reported rejected module declarations."

    $MarkerCount = @(Get-ChildItem -LiteralPath $VariantMarkerDir -Force).Count
    Assert-Condition ($MarkerCount -eq 0) `
        "No-fixtures: marker directory not empty: $VariantMarkerDir"
    Assert-Condition (-not ($ConsoleText -match 'RUREAL_FINGERPRINT_ENTRY:')) `
        "No-fixtures: entry invocation output unexpectedly found in console log."

    return [ordered]@{
        exitCode = $ExitCode
        modulesLoaded = $ModulesLoaded
        loadedModules = $LoadedModules
        interopBitfieldsSuccess = $true
        markerPresent = $false
        markerPath = [System.IO.Path]::Combine($VariantMarkerDir, 'my-module.entry')
        myModuleLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern $MyModulePattern
        moduleCountLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern 'Rureal runtime initialized: \d+ module\(s\) loaded'
        successLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern $SuccessPattern
        exitCodeLine = Get-FirstMatchingLineNumber -Text $LogText -Pattern '\*\*\*\* TEST COMPLETE\. EXIT CODE: 0 \*\*\*\*'
        conditionFailedCount = ([regex]::Matches($LogText, 'Condition failed')).Count
        logFabEosErrorCount = ([regex]::Matches($LogText, 'LogFab: Error: EOS is not initialized\.')).Count
        log = $LogPath
        consoleLog = $ConsoleLogPath
    }
}

$Metadata = [System.IO.Path]::Combine(
    $ProjectDir, 'Intermediate', 'Build', $Platform, 'x64', $Target, $Configuration, 'TargetMetadata.json')
$TargetReceipt = [System.IO.Path]::Combine($ProjectDir, 'Binaries', $Platform, "$Target.target")
$BinariesRust = [System.IO.Path]::Combine($ProjectDir, 'Binaries', 'Rust', $Platform)

$Variants = @(
    [pscustomobject]@{
        Key = 'missing'
        Module = 'rureal_fingerprint_missing'
        Expectation = 'missing'
        Manifest = [System.IO.Path]::Combine(
            $PluginRoot, 'Tests', 'Fixtures', 'Rust', 'rureal_fingerprint_missing', 'Cargo.toml')
    },
    [pscustomobject]@{
        Key = 'empty'
        Module = 'rureal_fingerprint_empty'
        Expectation = 'empty'
        Manifest = [System.IO.Path]::Combine(
            $PluginRoot, 'Tests', 'Fixtures', 'Rust', 'rureal_fingerprint_empty', 'Cargo.toml')
    },
    [pscustomobject]@{
        Key = 'mismatch'
        Module = 'rureal_fingerprint_mismatch'
        Expectation = 'mismatch'
        Manifest = [System.IO.Path]::Combine(
            $PluginRoot, 'Tests', 'Fixtures', 'Rust', 'rureal_fingerprint_mismatch', 'Cargo.toml')
    },
    [pscustomobject]@{
        Key = 'match'
        Module = 'rureal_fingerprint_match'
        Expectation = 'match'
        Manifest = [System.IO.Path]::Combine(
            $PluginRoot, 'Tests', 'Fixtures', 'Rust', 'rureal_fingerprint_match', 'Cargo.toml')
    }
)

Write-GateLine "runId=$RunId"
Write-GateLine "project=$Project"
Write-GateLine "editor=$Editor"
Write-GateLine "target=$Target configuration=$Configuration platform=$Platform architecture=$Architecture filter=$SmokeFilter"
Write-GateLine "logDir=$LogDir"
Write-GateLine "markerDir=$MarkerDir"
Write-GateLine "summaryLog=$SummaryLogPath"
Write-GateLine "receipt=$ReceiptPath"

$FailureMessages = [System.Collections.Generic.List[string]]::new()
$CleanupErrors = [System.Collections.Generic.List[string]]::new()
$RemovedArtifacts = [System.Collections.Generic.List[string]]::new()
$VariantResults = [System.Collections.Generic.List[object]]::new()
$StagedModules = [System.Collections.Generic.List[string]]::new()
$PreExistingFingerprints = @()
$PrecheckOk = $false
$ActiveEditorCount = $null
$TargetBefore = $null
$MetadataBefore = $null
$TargetAfterCleanup = $null
$MetadataAfterCleanup = $null
$TargetAfterRun = $null
$MetadataAfterRun = $null
$TargetHashMatch = $false
$MetadataHashMatch = $false
$RemainingAfterCleanup = @()
$FingerprintResidueCount = $null
$NoFixturesResult = $null

try {
    $ActiveEditors = @(Get-Process -Name 'UnrealEditor*' -ErrorAction SilentlyContinue)
    $ActiveEditorCount = $ActiveEditors.Count
    Assert-Condition ($ActiveEditors.Count -eq 0) (
        'Active UnrealEditor process(es) detected: ' +
        (($ActiveEditors | ForEach-Object { "$($_.ProcessName)[$($_.Id)]" }) -join ', ') +
        '. Close them before running this gate.')
    Write-GateLine 'precheck activeEditors=0'

    if (Test-Path -LiteralPath $BinariesRust -PathType Container) {
        $PreExistingFingerprints = @(Get-ChildItem -LiteralPath $BinariesRust -Force |
            Where-Object { $_.Name -like 'rureal_fingerprint_*' })
    }
    Assert-Condition ($PreExistingFingerprints.Count -eq 0) (
        "Pre-existing fingerprint fixture artifacts found in ${BinariesRust}: " +
        (($PreExistingFingerprints | ForEach-Object { $_.Name }) -join ', ') +
        '. Remove them before running this gate.')
    Write-GateLine 'precheck preexistingFingerprintFixtures=0'

    Assert-Condition (Test-Path -LiteralPath $TargetReceipt -PathType Leaf) `
        "Target receipt not found; build $Target first: $TargetReceipt"
    Assert-Condition (Test-Path -LiteralPath $Metadata -PathType Leaf) `
        "UBT target metadata not found; build $Target first: $Metadata"
    $TargetBefore = Get-Sha256Lower -Path $TargetReceipt
    $MetadataBefore = Get-Sha256Lower -Path $Metadata
    Write-GateLine "receipts before target=$TargetBefore metadata=$MetadataBefore"

    foreach ($Variant in $Variants) {
        Assert-Condition (Test-Path -LiteralPath $Variant.Manifest -PathType Leaf) `
            "Fixture manifest not found: $($Variant.Manifest)"
    }

    if (-not (Test-Path -LiteralPath $MarkerDir -PathType Container)) {
        [void][System.IO.Directory]::CreateDirectory($MarkerDir)
    }
    foreach ($MarkerKey in @('missing', 'empty', 'mismatch', 'match', 'no-fixtures')) {
        $MarkerSubdir = [System.IO.Path]::Combine($MarkerDir, $MarkerKey)
        if (Test-Path -LiteralPath $MarkerSubdir -PathType Leaf) {
            throw "MarkerDir entry is a file where a directory is required: $MarkerSubdir"
        }
        if (Test-Path -LiteralPath $MarkerSubdir -PathType Container) {
            $ExistingMarkers = @(Get-ChildItem -LiteralPath $MarkerSubdir -Force)
            Assert-Condition ($ExistingMarkers.Count -eq 0) (
                "Marker directory must be empty before run: $MarkerSubdir " +
                "(contains $($ExistingMarkers.Count) item(s)); use a fresh -MarkerDir or -RunId.")
        }
        else {
            [void][System.IO.Directory]::CreateDirectory($MarkerSubdir)
        }
    }
    $PrecheckOk = $true

    foreach ($Variant in $Variants) {
        $StageLog = [System.IO.Path]::Combine($LogDir, "$Prefix-$($Variant.Key)-stage.log")
        $VariantLog = [System.IO.Path]::Combine($LogDir, "$Prefix-$($Variant.Key).log")
        $VariantConsoleLog = [System.IO.Path]::Combine($LogDir, "$Prefix-$($Variant.Key).console.log")
        $VariantMarkerDir = [System.IO.Path]::Combine($MarkerDir, $Variant.Key)

        $StageInfo = Invoke-StageFixture -ManifestPath $Variant.Manifest `
            -ModuleName $Variant.Module -StageLogPath $StageLog
        $StagedModules.Add($Variant.Module)
        Write-GateLine "staged variant=$($Variant.Key) module=$($Variant.Module) library=$($StageInfo.Library) manifest=$($StageInfo.Manifest)"

        try {
            $ExitCode = Invoke-ColdStart -Label $Variant.Key -LogPath $VariantLog `
                -ConsoleLogPath $VariantConsoleLog -VariantMarkerDir $VariantMarkerDir
            $Result = Assert-VariantRun -Key $Variant.Key -ModuleName $Variant.Module `
                -Expectation $Variant.Expectation -LogPath $VariantLog `
                -ConsoleLogPath $VariantConsoleLog -ExitCode $ExitCode `
                -VariantMarkerDir $VariantMarkerDir
            $Result['manifest'] = $StageInfo.Manifest
            $Result['library'] = $StageInfo.Library
            $Result['stageLog'] = $StageLog
            $VariantResults.Add($Result)
            Write-GateLine (
                "PASS variant=$($Variant.Key) module=$($Variant.Module) exit=$($Result.exitCode) " +
                "modules=$($Result.modulesLoaded) interop=Success marker=$($Result.markerPresent) " +
                "diagnosticLine=$($Result.diagnosticLine) loadedLine=$($Result.fixtureLoadedLine) " +
                "myModuleLine=$($Result.myModuleLine) moduleCountLine=$($Result.moduleCountLine) " +
                "successLine=$($Result.successLine) exitLine=$($Result.exitCodeLine) " +
                "conditionFailed=$($Result.conditionFailedCount) logFabEos=$($Result.logFabEosErrorCount) " +
                "log=$VariantLog")
        }
        finally {
            try {
                $RemovedHere = @(Remove-StagedFixture -ModuleName $Variant.Module)
                foreach ($RemovedPath in $RemovedHere) {
                    $RemovedArtifacts.Add($RemovedPath)
                    Write-GateLine "cleanup removed=$RemovedPath"
                }
                [void]$StagedModules.Remove($Variant.Module)
            }
            catch {
                $Message = "Variant '$($Variant.Key)': cleanup failed: $($_.Exception.Message)"
                $CleanupErrors.Add($Message)
                $FailureMessages.Add($Message)
                Write-GateLine "FAIL: $Message"
            }
        }
    }
}
catch {
    $FailureMessages.Add($_.Exception.Message)
    Write-GateLine "FAIL: $($_.Exception.Message)"
}
finally {
    foreach ($StagedModule in @($StagedModules)) {
        try {
            $RemovedRemaining = @(Remove-StagedFixture -ModuleName $StagedModule)
            foreach ($RemovedPath in $RemovedRemaining) {
                $RemovedArtifacts.Add($RemovedPath)
                Write-GateLine "cleanup removed=$RemovedPath"
            }
            [void]$StagedModules.Remove($StagedModule)
        }
        catch {
            $Message = "Cleanup failed for staged module '$StagedModule': $($_.Exception.Message)"
            $CleanupErrors.Add($Message)
            $FailureMessages.Add($Message)
            Write-GateLine "FAIL: $Message"
        }
    }
    if ($PrecheckOk) {
        try {
            $Swept = @(Remove-AllFingerprintArtifacts)
            foreach ($SweptPath in $Swept) {
                $RemovedArtifacts.Add($SweptPath)
                Write-GateLine "cleanup swept=$SweptPath"
            }
        }
        catch {
            $Message = "Fingerprint artifact sweep failed: $($_.Exception.Message)"
            $CleanupErrors.Add($Message)
            $FailureMessages.Add($Message)
            Write-GateLine "FAIL: $Message"
        }
    }

    if (Test-Path -LiteralPath $BinariesRust -PathType Container) {
        $RemainingEntries = @(Get-ChildItem -LiteralPath $BinariesRust -Force | Sort-Object Name)
        $RemainingAfterCleanup = @($RemainingEntries | ForEach-Object { $_.Name })
        $FingerprintResidueCount = @($RemainingEntries |
            Where-Object { $_.Name -like 'rureal_fingerprint_*' }).Count
    }
    else {
        $RemainingAfterCleanup = @()
        $FingerprintResidueCount = 0
    }
    if ($PrecheckOk) {
        if ($FingerprintResidueCount -ne 0) {
            $Message = "Fingerprint fixture residue remains in ${BinariesRust}: " +
                (($RemainingAfterCleanup | Where-Object { $_ -like 'rureal_fingerprint_*' }) -join ', ')
            $CleanupErrors.Add($Message)
            $FailureMessages.Add($Message)
            Write-GateLine "FAIL: $Message"
        }
        else {
            Write-GateLine "cleanup residue=0 remaining=$($RemainingAfterCleanup -join ',')"
        }
    }
    else {
        Write-GateLine "cleanup precheck-incomplete remaining=$($RemainingAfterCleanup -join ',')"
    }

    try {
        if (Test-Path -LiteralPath $TargetReceipt -PathType Leaf) {
            $TargetAfterCleanup = Get-Sha256Lower -Path $TargetReceipt
        }
        if (Test-Path -LiteralPath $Metadata -PathType Leaf) {
            $MetadataAfterCleanup = Get-Sha256Lower -Path $Metadata
        }
    }
    catch {
        $Message = "Failed to hash target receipts after cleanup: $($_.Exception.Message)"
        $CleanupErrors.Add($Message)
        $FailureMessages.Add($Message)
        Write-GateLine "FAIL: $Message"
    }
    $TargetHashMatch = ($null -ne $TargetBefore) -and ($TargetAfterCleanup -eq $TargetBefore)
    $MetadataHashMatch = ($null -ne $MetadataBefore) -and ($MetadataAfterCleanup -eq $MetadataBefore)
    Write-GateLine "receipts afterCleanup target=$TargetAfterCleanup metadata=$MetadataAfterCleanup targetMatch=$TargetHashMatch metadataMatch=$MetadataHashMatch"
    if ($null -ne $TargetBefore -and -not $TargetHashMatch) {
        $Message = "Target receipt SHA256 changed: before=$TargetBefore afterCleanup=$TargetAfterCleanup"
        $FailureMessages.Add($Message)
        Write-GateLine "FAIL: $Message"
    }
    if ($null -ne $MetadataBefore -and -not $MetadataHashMatch) {
        $Message = "TargetMetadata.json SHA256 changed: before=$MetadataBefore afterCleanup=$MetadataAfterCleanup"
        $FailureMessages.Add($Message)
        Write-GateLine "FAIL: $Message"
    }
    $TargetAfterRun = $TargetAfterCleanup
    $MetadataAfterRun = $MetadataAfterCleanup
}

if ($FailureMessages.Count -eq 0) {
    if ($VariantResults.Count -ne 4) {
        $Message = "Expected 4 variant results, found $($VariantResults.Count)."
        $FailureMessages.Add($Message)
        Write-GateLine "FAIL: $Message"
    }
    elseif ($FingerprintResidueCount -ne 0) {
        $Message = "Refusing no-fixtures cold start with fingerprint residue present."
        $FailureMessages.Add($Message)
        Write-GateLine "FAIL: $Message"
    }
    else {
        try {
            $NoFixturesLog = [System.IO.Path]::Combine($LogDir, "$Prefix-no-fixtures.log")
            $NoFixturesConsoleLog = [System.IO.Path]::Combine($LogDir, "$Prefix-no-fixtures.console.log")
            $NoFixturesMarkerDir = [System.IO.Path]::Combine($MarkerDir, 'no-fixtures')
            $NoFixturesExitCode = Invoke-ColdStart -Label 'no-fixtures' -LogPath $NoFixturesLog `
                -ConsoleLogPath $NoFixturesConsoleLog -VariantMarkerDir $NoFixturesMarkerDir
            $NoFixturesResult = Assert-NoFixturesRun -LogPath $NoFixturesLog `
                -ConsoleLogPath $NoFixturesConsoleLog -ExitCode $NoFixturesExitCode `
                -VariantMarkerDir $NoFixturesMarkerDir
            Write-GateLine (
                "PASS no-fixtures exit=$($NoFixturesResult.exitCode) modules=$($NoFixturesResult.modulesLoaded) " +
                "loaded=$($NoFixturesResult.loadedModules -join ',') interop=Success marker=$($NoFixturesResult.markerPresent) " +
                "myModuleLine=$($NoFixturesResult.myModuleLine) moduleCountLine=$($NoFixturesResult.moduleCountLine) " +
                "successLine=$($NoFixturesResult.successLine) exitLine=$($NoFixturesResult.exitCodeLine) " +
                "conditionFailed=$($NoFixturesResult.conditionFailedCount) logFabEos=$($NoFixturesResult.logFabEosErrorCount) " +
                "log=$NoFixturesLog")
        }
        catch {
            $FailureMessages.Add("No-fixtures: $($_.Exception.Message)")
            Write-GateLine "FAIL: No-fixtures: $($_.Exception.Message)"
        }
    }
}

if ($null -ne $NoFixturesResult) {
    if (Test-Path -LiteralPath $TargetReceipt -PathType Leaf) {
        $TargetAfterRun = Get-Sha256Lower -Path $TargetReceipt
    }
    if (Test-Path -LiteralPath $Metadata -PathType Leaf) {
        $MetadataAfterRun = Get-Sha256Lower -Path $Metadata
    }
    $TargetHashMatch = ($TargetHashMatch) -and ($TargetAfterRun -eq $TargetBefore)
    $MetadataHashMatch = ($MetadataHashMatch) -and ($MetadataAfterRun -eq $MetadataBefore)
    Write-GateLine "receipts afterRun target=$TargetAfterRun metadata=$MetadataAfterRun targetMatch=$TargetHashMatch metadataMatch=$MetadataHashMatch"
    if ($TargetHashMatch -eq $false) {
        $Message = "Target receipt SHA256 changed after no-fixtures run: before=$TargetBefore afterRun=$TargetAfterRun"
        $FailureMessages.Add($Message)
        Write-GateLine "FAIL: $Message"
    }
    if ($MetadataHashMatch -eq $false) {
        $Message = "TargetMetadata.json SHA256 changed after no-fixtures run: before=$MetadataBefore afterRun=$MetadataAfterRun"
        $FailureMessages.Add($Message)
        Write-GateLine "FAIL: $Message"
    }
}

$Success = ($FailureMessages.Count -eq 0) -and
    $PrecheckOk -and
    ($VariantResults.Count -eq 4) -and
    ($null -ne $NoFixturesResult) -and
    ($FingerprintResidueCount -eq 0) -and
    $TargetHashMatch -and
    $MetadataHashMatch

$Receipt = [ordered]@{
    runId = $RunId
    finishedAt = (Get-Date).ToString('o')
    success = $Success
    failure = if ($FailureMessages.Count -gt 0) { $FailureMessages -join ' | ' } else { $null }
    project = $Project
    editor = $Editor
    target = $Target
    configuration = $Configuration
    platform = $Platform
    architecture = $Architecture
    smokeFilter = $SmokeFilter
    logDir = $LogDir
    markerDir = $MarkerDir
    summaryLog = $SummaryLogPath
    precheck = [ordered]@{
        completed = $PrecheckOk
        activeEditors = $ActiveEditorCount
        preexistingFingerprintFixtures = @($PreExistingFingerprints | ForEach-Object { $_.Name })
    }
    receipts = [ordered]@{
        targetReceipt = [ordered]@{
            path = $TargetReceipt
            before = $TargetBefore
            afterCleanup = $TargetAfterCleanup
            afterRun = $TargetAfterRun
            match = $TargetHashMatch
        }
        targetMetadata = [ordered]@{
            path = $Metadata
            before = $MetadataBefore
            afterCleanup = $MetadataAfterCleanup
            afterRun = $MetadataAfterRun
            match = $MetadataHashMatch
        }
    }
    artifacts = [ordered]@{
        binariesRust = $BinariesRust
        removed = @($RemovedArtifacts)
        remainingAfterCleanup = @($RemainingAfterCleanup)
        fingerprintResidue = $FingerprintResidueCount
        cleanupErrors = @($CleanupErrors)
    }
    variants = @($VariantResults)
    noFixtures = $NoFixturesResult
}
[System.IO.File]::WriteAllText(
    $ReceiptPath,
    ($Receipt | ConvertTo-Json -Depth 12) + [Environment]::NewLine,
    [System.Text.UTF8Encoding]::new($false))
Write-GateLine "receipt=$ReceiptPath"
Write-GateLine "summaryLog=$SummaryLogPath"

if ($Success) {
    Write-GateLine "RESULT: SUCCESS runId=$RunId variants=$($VariantResults.Count) noFixtures=1 residue=0"
    exit 0
}
Write-GateLine "RESULT: FAILURE runId=$RunId failures=$($FailureMessages.Count)"
exit 1
