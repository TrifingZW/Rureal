#Requires -Version 7.4
<#
.SYNOPSIS
    Exercise the real M5-04 tag, object/trace channel and profile catalogs in a new UE 5.8 project.
.DESCRIPTION
    Reuse xtask new --game and the plugin sources, not an external template, existing project
    configuration or staged DLL. Use -Cook for four fresh Win64 Game archives and query receipts.
    See RurealContentCatalogFixture.md. Never point OutputDirectory at an existing directory.
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory)] [string] $EngineRoot,
    [Parameter(Mandatory)] [string] $OutputDirectory,
    [switch] $Cook,
    [ValidateSet('Development', 'Shipping')] [string] $Configuration = 'Development',
    [ValidateRange(30, 7200)] [int] $StartupTimeoutSeconds = 600,
    [ValidateRange(60, 21600)] [int] $BuildTimeoutSeconds = 3600
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'RurealContentCatalogCases.ps1')

function Assert-CatalogPath([string] $Path) {
    for ($Node = [IO.DirectoryInfo]::new($Path); $null -ne $Node; $Node = $Node.Parent) {
        if ($Node.Exists -and ($Node.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Reparse point in fixture path: $($Node.FullName)"
        }
    }
}

function Get-CatalogHash([string] $Path) {
    $File = Get-Item -LiteralPath $Path -Force
    if ($File -isnot [IO.FileInfo] -or $File.Length -eq 0 -or ($File.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a nonempty regular file: $Path"
    }
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Reset-CatalogSnapshot([string] $Root) {
    # A fresh capture must be produced by the exporter, not inherited from an earlier run.
    if (Test-Path -LiteralPath $Root) { Remove-Item -LiteralPath $Root -Recurse -Force }
    if (Test-Path -LiteralPath $Root) { throw "Could not remove the old capture: $Root" }
    # ProjectIntermediateDir follows the Editor user directory, which is new for every phase.
    $Content = Split-Path -Parent $Root
    foreach ($Name in 'GameplayTags.tsv', 'Collision.tsv') {
        $Default = Join-Path $Content $Name
        if (Test-Path -LiteralPath $Default) { Remove-Item -LiteralPath $Default -Force }
    }
}

function Assert-CatalogDefaultSnapshotsAbsent([string] $Root) {
    $Content = Split-Path -Parent $Root
    foreach ($Name in 'GameplayTags.tsv', 'Collision.tsv') {
        $Default = Join-Path $Content $Name
        if (Test-Path -LiteralPath $Default) {
            throw "An explicit catalog capture must not write the default snapshot: $Default"
        }
    }
}

function Copy-CatalogSource([string] $Source, [string] $Destination) {
    $Item = Get-Item -LiteralPath $Source -Force
    if ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked source: $Source" }
    if (!$Item.PSIsContainer) {
        [IO.File]::Copy($Source, $Destination)
        return
    }
    $null = [IO.Directory]::CreateDirectory($Destination)
    foreach ($Child in $Item.EnumerateFileSystemInfos()) {
        # UBT writes local EngineDir props. Do not copy another installation's absolute paths.
        if ($Child.Name -in @('.git', 'Binaries', 'Intermediate', 'Saved', 'target') -or
            ($Item.Name -in 'RurealGlue', 'Scripts' -and $Child.Name -in 'bin', 'obj') -or
            $Child.Name -like '*.csproj.props') { continue }
        Copy-CatalogSource $Child.FullName (Join-Path $Destination $Child.Name)
    }
}

function Stop-CatalogProcess([Diagnostics.Process] $Process) {
    if (!$Process.HasExited) {
        try { $Process.Kill($true) } catch [InvalidOperationException] { if (!$Process.HasExited) { throw } }
        if (!$Process.WaitForExit(10000)) { throw "Cannot stop fixture process $($Process.Id)." }
    }
}

# Preserve unfiltered output, including compiler diagnostics for expected failures. Drain both pipes.
function Invoke-CatalogTool([string] $Log, [string[]] $Arguments, [switch] $Reject) {
    $Info = [Diagnostics.ProcessStartInfo]::new($Rtk)
    $Info.WorkingDirectory = $Rust
    $Info.UseShellExecute = $false
    $Info.RedirectStandardOutput = $true
    $Info.RedirectStandardError = $true
    $Info.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
    $Info.StandardErrorEncoding = $Info.StandardOutputEncoding
    $Info.Environment['EngineDir'] = $EngineRoot
    $Info.Environment['RUREAL_CATALOG_ROOT'] = $OutputDirectory
    $Info.Environment['CARGO_TARGET_DIR'] = Join-Path $OutputDirectory 'CargoTarget'
    $Info.Environment['CARGO_TERM_COLOR'] = 'never'
    $Info.ArgumentList.Add('proxy')
    foreach ($Arg in $Arguments) { $Info.ArgumentList.Add($Arg) }
    $Step = [ordered] @{ arguments = $Arguments; log = $Log; expectedFailure = [bool] $Reject; exitCode = $null }
    $Report.commands.Add($Step)
    $Process = [Diagnostics.Process]::Start($Info)
    try {
        $Stdout = $Process.StandardOutput.ReadToEndAsync()
        $Stderr = $Process.StandardError.ReadToEndAsync()
        $TimedOut = !$Process.WaitForExit(1000 * $BuildTimeoutSeconds)
        if ($TimedOut) { Stop-CatalogProcess $Process }
        $Step.exitCode = $Process.ExitCode
        $Text = $Stdout.GetAwaiter().GetResult() + "`n" + $Stderr.GetAwaiter().GetResult()
        [IO.File]::WriteAllText($Log, $Text)
        if ($TimedOut -or (($Step.exitCode -eq 0) -eq [bool] $Reject)) {
            throw "Unexpected exit $($Step.exitCode) (timeout=$TimedOut, expected failure=$Reject): $Log"
        }
        return $Text
    } finally {
        Stop-CatalogProcess $Process
        $Process.Dispose()
    }
}

function Invoke-CatalogEditor([string] $Directory, [string] $Conflict, [System.Collections.IDictionary] $Case) {
    $Capture = [guid]::NewGuid().ToString('N')
    $Case.capture = $Capture
    $Log = Join-Path $Directory 'editor.log'
    $User = Join-Path $Directory 'editor-user'
    $Root = Join-Path $User "Intermediate/Rureal/Content/Catalog/$Capture"
    Reset-CatalogSnapshot $Root
    $Started = [DateTime]::UtcNow
    $Case.captureStartedUtc = $Started.ToString('o')
    $Switches = @(
        '"{0}"' -f $Project
        '-unattended -nullrhi -nosplash -nop4 -NoLiveCoding -NoCompile -NoHotReload -NoCrashReportClient -forcelogflush'
        '-userdir="{0}" -abslog="{1}"' -f $User, $Log
        '-ExecCmds="Automation RunTests Rureal.ContentSnapshotCatalogExport" -TestExit="Automation Test Queue Empty"'
        "-RurealCatalogCapture=$Capture"
    )
    if ($Conflict) {
        $Switches += "-RurealCatalogConflict=$Conflict"
        $null = [IO.Directory]::CreateDirectory($Root)
        foreach ($File in 'GameplayTags.tsv', 'Collision.tsv') {
            [IO.File]::Copy((Join-Path $LastGood $File), (Join-Path $Root $File))
        }
    }
    $Info = [Diagnostics.ProcessStartInfo]::new($Editor, ($Switches -join ' '))
    $Info.UseShellExecute = $false
    $Info.WorkingDirectory = $HostRoot
    $Case.editorArguments = $Info.Arguments
    $Process = [Diagnostics.Process]::Start($Info)
    try {
        if (!$Process.WaitForExit(1000 * $StartupTimeoutSeconds) -or $Process.ExitCode -ne 0) {
            throw "Editor failed or timed out: $Log"
        }
    } finally {
        Stop-CatalogProcess $Process
        $Process.Dispose()
    }
    Assert-CatalogAutomation $Log
    Assert-CatalogDefaultSnapshotsAbsent $Root
    foreach ($File in 'GameplayTags.tsv', 'Collision.tsv') {
        $Source = Join-Path $Root $File
        if ($Conflict) {
            if ((Get-CatalogHash $Source) -cne (Get-CatalogHash (Join-Path $LastGood $File)) -or
                [IO.File]::GetLastWriteTimeUtc($Source) -ne [IO.File]::GetLastWriteTimeUtc((Join-Path $LastGood $File))) {
                throw "A failed editor export replaced $Source"
            }
            $Source = Join-Path $Root "Rejected/$File"
        } elseif ([IO.File]::GetCreationTimeUtc($Source) -lt $Started.AddSeconds(-1)) {
            throw "The catalog snapshot was not created by this Editor run: $Source"
        } elseif ([IO.File]::GetLastWriteTimeUtc($Source) -ne [datetime]::new(2000, 1, 1, 0, 0, 0, [DateTimeKind]::Utc)) {
            throw "The second catalog export did not preserve the sentinel timestamp: $Source"
        }
        [IO.File]::Copy($Source, (Join-Path $Directory $File))
    }
}

function Invoke-CatalogGeneration([string] $Directory, [string] $Conflict) {
    foreach ($Category in 'gameplay-tags', 'collision', 'catalogs') {
        if (($Conflict -eq 'tag' -and $Category -eq 'collision') -or
            ($Conflict -in 'profile', 'channel' -and $Category -eq 'gameplay-tags')) { continue }
        $Snapshot = switch ($Category) {
            'gameplay-tags' { Join-Path $Directory 'GameplayTags.tsv' }
            'collision'     { Join-Path $Directory 'Collision.tsv' }
            'catalogs'      { $Directory }
        }
        $Module = Join-Path $Directory "$Category.rs"
        $Arguments = @('cargo', 'xtask', 'content', $Category, $Snapshot, $Module)
        # Subsequent phases replace a real previous generation, never just an empty output.
        if ($LastGood) { [IO.File]::Copy((Join-Path $LastGood "$Category.rs"), $Module) }
        if (!$Conflict) {
            $First = Invoke-CatalogTool (Join-Path $Directory "$Category.generated.log") $Arguments
            if ($First.Replace("`r", '').Split("`n") -cnotcontains "generated: $Module") { throw "Missing generated verdict: $Module" }
        }
        $Hash = Get-CatalogHash $Module
        $Sentinel = [datetime]::new(2000, 1, 1, 0, 0, 0, [DateTimeKind]::Utc)
        [IO.File]::SetLastWriteTimeUtc($Module, $Sentinel)
        if ($Conflict) {
            $ErrorText = Invoke-CatalogTool (Join-Path $Directory "$Category.rejected.log") $Arguments -Reject
            $Symbol = $CatalogSymbols[$Conflict]
            if (!$ErrorText.Contains("conflicts with") -or !$ErrorText.Contains("Rust constant $Symbol")) {
                throw "Expected a diagnostic naming $Symbol, not an unrelated error."
            }
        } else {
            $Second = Invoke-CatalogTool (Join-Path $Directory "$Category.unchanged.log") $Arguments
            if ($Second.Replace("`r", '').Split("`n") -cnotcontains "unchanged: $Module") { throw "Missing unchanged verdict: $Module" }
        }
        if ((Get-CatalogHash $Module) -cne $Hash -or [IO.File]::GetLastWriteTimeUtc($Module) -ne $Sentinel) {
            throw "No-op or rejection touched $Module"
        }
    }
}

function New-CatalogQueryPlan([string] $Directory, [string] $Phase) {
    $Exe = Join-Path $Directory 'consumer.exe'
    $Source = Join-Path $Rust 'xtask/tests/content_catalog_consumer.rs'
    $Arguments = @('rustc', '--edition=2024', '--cfg', "catalog_$Phase", $Source)
    $null = Invoke-CatalogTool (Join-Path $Directory 'compile.log') ($Arguments + @('-o', $Exe))
    $PlanFile = Join-Path $Directory 'plan.txt'
    $null = Invoke-CatalogTool (Join-Path $Directory 'consumer.log') @($Exe, $PlanFile)
    $Plan = [Text.UTF8Encoding]::new($false, $true).GetString([IO.File]::ReadAllBytes($PlanFile))
    if (!$Plan.Equals((Get-ExpectedCatalogPlan $Phase $History), [StringComparison]::Ordinal)) {
        throw "Compiled consumer disagrees with live rows: $PlanFile"
    }
    foreach ($Key in 'old', 'new') {
        if ($History[$Phase].ContainsKey($Key)) { continue }
        $Bad = $Arguments + @('--cfg', "catalog_check_$Key", '--emit=metadata', '--error-format=json', '-o', (Join-Path $Directory "$Key.rmeta"))
        $Errors = Invoke-CatalogTool (Join-Path $Directory "$Key.missing.log") $Bad -Reject
        $Missing = foreach ($Line in $Errors.Split("`n")) {
            if (!$Line.StartsWith('{')) { continue }
            $Diagnostic = ConvertFrom-Json -InputObject $Line
            if ($Diagnostic.PSObject.Properties['code'] -and $Diagnostic.code -and $Diagnostic.code.code -eq 'E0425') {
                $Diagnostic.message
            }
        }
        $Upper = $Key.ToUpperInvariant()
        foreach ($Symbol in "TAG_RUREAL_CATALOG_$Upper", "CHANNEL_RUREALCATALOG${Upper}OBJECT",
            "CHANNEL_RUREALCATALOG${Upper}TRACE", "PROFILE_RUREALCATALOG${Upper}PROFILE") {
            if (!($Missing -cmatch [regex]::Escape(('`' + $Symbol + '`')))) { throw "Expected missing $Symbol in $Phase" }
        }
    }
    return $Plan
}

function Set-CatalogPlanField([string] $Plan, [int] $RowIndex, [int] $FieldIndex, [string] $Value) {
    # Plan layout: phase + state:tag:object:slot:query:trace:slot:query:profile rows.
    $Rows = $Plan.Split('+')
    if ($RowIndex -lt 0 -or $RowIndex -ge $Rows.Count) { throw "Plan row out of range: $RowIndex" }
    $Fields = $Rows[$RowIndex].Split(':')
    if ($FieldIndex -lt 0 -or $FieldIndex -ge $Fields.Count) { throw "Plan field out of range: $FieldIndex" }
    $Fields[$FieldIndex] = $Value
    $Rows[$RowIndex] = $Fields -join ':'
    return $Rows -join '+'
}

function Invoke-CookedCatalog([string] $Directory, [string] $Plan, [System.Collections.IDictionary] $Case) {
    $Case.cook = 'Failed'
    $Archive = Join-Path $Directory 'archive'
    $Stage = Join-Path $Directory 'stage'
    $Arguments = @('cmd.exe', '/d', '/c', 'call', $Uat, 'BuildCookRun', "-project=$Project", "-target=$Target",
        '-platform=Win64', "-clientconfig=$Configuration", '-build', '-cook', '-map=/Engine/Maps/Entry',
        '-stage', '-pak', '-archive', "-stagingdirectory=$Stage", "-archivedirectory=$Archive", '-unattended', '-nop4', '-utf8output')
    $UatText = Invoke-CatalogTool (Join-Path $Directory 'uat.log') $Arguments
    if ([string]::IsNullOrWhiteSpace($UatText)) { throw "Missing UAT output: $Directory" }
    $Game = Join-Path $Archive "Windows/$Target"
    $Name = if ($Configuration -eq 'Shipping') { "$Target-Win64-Shipping.exe" } else { "$Target.exe" }
    $Exe = Join-Path $Game "Binaries/Win64/$Name"
    Assert-CatalogPath (Split-Path -Parent $Exe)
    $Case.gameSha256 = Get-CatalogHash $Exe
    $Case.packages = [ordered] @{}
    foreach ($File in Get-ChildItem -LiteralPath (Join-Path $Game 'Content/Paks') -File -Recurse) {
        if ($File.Extension -in '.pak', '.utoc', '.ucas') {
            $Case.packages[[IO.Path]::GetRelativePath($Game, $File.FullName)] = Get-CatalogHash $File.FullName
        }
    }
    if (!($Case.packages.Keys -match '\.pak$')) { throw "Missing packaged content in $Game" }
    $Case.cook = 'Passed'
    Invoke-CatalogGame $Exe $Directory $Plan $Case
    if ($Plan.StartsWith('rename+', [StringComparison]::Ordinal)) {
        # Keep 44 as the historical retirement control and add 40-43 for the parser,
        # tag, channel and profile branches. Each one is a separate fresh Game run.
        $Case.controls = [ordered] @{}
        $Plans = [ordered] @{
            '40' = [ordered] @{
                plan = (@($Plan.Split('+')[0], $Plan.Split('+')[1]) -join '+')
                row = 0
            }
            '41' = [ordered] @{
                plan = Set-CatalogPlanField $Plan 1 1 'Rureal.Catalog.Missing'
                row = 1
            }
            '42' = [ordered] @{
                plan = Set-CatalogPlanField $Plan 1 2 'RurealCatalogMissingObject'
                row = 1
            }
            '43' = [ordered] @{
                plan = Set-CatalogPlanField $Plan 1 8 'RurealCatalogMissingProfile'
                row = 1
            }
            '44' = [ordered] @{
                plan = $Plan.Replace('rename+', 'delete+').Replace('+live:Rureal.Catalog.New:', '+retired:Rureal.Catalog.New:')
                row = 4
            }
        }
        foreach ($Code in $Plans.Keys) {
            $ControlDirectory = if ($Code -eq '44') {
                Join-Path $Directory 'retirement-control'
            } else {
                Join-Path $Directory "failure-$Code"
            }
            $null = [IO.Directory]::CreateDirectory($ControlDirectory)
            $Control = [ordered] @{
                status = 'Failed'; probe = 'Failed'; expectedCode = [int] $Code
                expectedRow = $Plans[$Code].row; plan = $Plans[$Code].plan
            }
            $Case.controls[$Code] = $Control
            Invoke-CatalogGame $Exe $ControlDirectory $Plans[$Code].plan $Control `
                -ExpectFailureCode ([int] $Code) -ExpectFailureRow $Plans[$Code].row
        }
        # Preserve the documented cases.rename.control.probe field for the retirement control.
        $Case.control = $Case.controls['44']
    }
}

function Invoke-CatalogGame([string] $Exe, [string] $Directory, [string] $Plan,
    [System.Collections.IDictionary] $Case, [switch] $ExpectRetirementFailure,
    [int] $ExpectFailureCode = 0, [int] $ExpectFailureRow = 0) {
    if ($ExpectFailureCode -ne 0 -and ($ExpectFailureCode -lt 40 -or $ExpectFailureCode -gt 44)) {
        throw "Unexpected catalog failure code: $ExpectFailureCode"
    }
    if ($ExpectFailureCode -ne 0 -and ($ExpectFailureRow -lt 0 -or $ExpectFailureRow -gt 4)) {
        throw "Unexpected catalog failure row: $ExpectFailureRow"
    }
    $ExpectFailure = $ExpectRetirementFailure -or $ExpectFailureCode -ne 0
    $Case.status = 'Failed'
    $Case.probe = 'Failed'
    $Run = [guid]::NewGuid().ToString('N')
    $Case.probeRunId = $Run
    $User = Join-Path $Directory 'game-user'
    $Log = Join-Path $Directory 'game.log'
    $Receipt = Join-Path $User "Saved/Rureal/ContentCatalogProbe/$Run.txt"
    if (Test-Path -LiteralPath $User) { throw "Stale Game user directory: $User" }
    $Case.gameArguments = '-nullrhi -unattended -nosplash -userdir="{0}" -abslog="{1}" -RurealContentCatalogProbe={2} -RurealCatalogPlan="{3}"' -f $User, $Log, $Run, $Plan
    $Info = [Diagnostics.ProcessStartInfo]::new($Exe, $Case.gameArguments)
    $Info.WorkingDirectory = Split-Path -Parent $Exe
    $Info.UseShellExecute = $false
    $Process = [Diagnostics.Process]::Start($Info)
    try {
        $Case.gamePid = $Process.Id
        $Watch = [Diagnostics.Stopwatch]::StartNew()
        while (![IO.File]::Exists($Receipt)) {
            if ($Process.HasExited -or $Watch.Elapsed.TotalSeconds -ge $StartupTimeoutSeconds) {
                throw "Game exited or timed out without a receipt: $Receipt"
            }
            Start-Sleep -Milliseconds 150
        }
        Assert-CatalogPath (Split-Path -Parent $Receipt)
        $Case.receiptSha256 = Get-CatalogHash $Receipt
        $Copy = Join-Path $Directory 'receipt.txt'
        [IO.File]::Copy($Receipt, $Copy)
        $Text = [Text.UTF8Encoding]::new($false, $true).GetString([IO.File]::ReadAllBytes($Copy))
        if ($ExpectFailure) {
            $Case.expectedFailureCode = if ($ExpectFailureCode -ne 0) { $ExpectFailureCode } else { 44 }
            $Case.expectedFailureRow = if ($ExpectFailureCode -ne 0) { $ExpectFailureRow } else { 4 }
        }
        $Expected = if ($ExpectFailureCode -ne 0) { "FAIL: catalog-v1 $Run $ExpectFailureCode row=$ExpectFailureRow`n" }
                    elseif ($ExpectRetirementFailure) { "FAIL: catalog-v1 $Run 44 row=4`n" }
                    else { "PASS: catalog-v1 $Run $Configuration $Plan`n" }
        if (!$Text.Equals($Expected, [StringComparison]::Ordinal)) { throw "Wrong cooked catalog receipt: $Text" }
    } finally {
        Stop-CatalogProcess $Process
        $Process.Dispose()
    }
    $Case.status = 'Passed'
    $Case.probe = if ($ExpectFailure) { 'RejectedAsExpected' } else { 'Passed' }
}

if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
    throw 'This fixture requires x64 PowerShell 7.4+ on Windows.'
}
$Plugin = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$EngineRoot = (Get-Item -LiteralPath $EngineRoot -Force).FullName
# Accept the UE installation root as well as its Engine directory.
$InstalledEngine = Join-Path $EngineRoot 'Engine'
if (!(Test-Path -LiteralPath (Join-Path $EngineRoot 'Build/Build.version')) -and
    (Test-Path -LiteralPath (Join-Path $InstalledEngine 'Build/Build.version'))) {
    $EngineRoot = $InstalledEngine
}
$OutputDirectory = [IO.Path]::TrimEndingDirectorySeparator($ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory))
Assert-CatalogPath $OutputDirectory
Assert-CatalogPath $Plugin
Assert-CatalogPath $EngineRoot
if ($OutputDirectory -notmatch '^[A-Za-z]:\\[A-Za-z0-9_.\\-]+$' -or $EngineRoot -match '[%!"^&|<>\r\n]' -or
    (Test-Path -LiteralPath $OutputDirectory)) {
    throw 'Use a fresh short local output path with no spaces or metacharacters, and a cmd-safe Engine path.'
}
$ProtectedRoots = @($EngineRoot, $Plugin)
$Owner = [IO.DirectoryInfo]::new($Plugin).Parent
if ($Owner.Name -eq 'Plugins' -and $Owner.Parent) { $ProtectedRoots += $Owner.Parent.FullName }
foreach ($Root in $ProtectedRoots) {
    if ($OutputDirectory.StartsWith(($Root.TrimEnd('\') + '\'), [StringComparison]::OrdinalIgnoreCase)) {
        throw "Keep evidence outside the engine, plugin and project: $Root"
    }
}
$null = New-Item -ItemType Directory -Path $OutputDirectory
$Configuration = if ($Configuration -eq 'Shipping') { 'Shipping' } else { 'Development' }
$Target = 'RsCatalog'
$HostRoot = Join-Path $OutputDirectory $Target
$Project = Join-Path $HostRoot "$Target.uproject"
$LocalPlugin = Join-Path $HostRoot 'Plugins/Rureal'
$Rust = Join-Path $LocalPlugin 'Rust'
$Editor = Join-Path $EngineRoot 'Binaries/Win64/UnrealEditor-Cmd.exe'
$Build = Join-Path $EngineRoot 'Build/BatchFiles/Build.bat'
$Uat = Join-Path $EngineRoot 'Build/BatchFiles/RunUAT.bat'
$LastGood = $null
$History = @{}
$Report = [ordered] @{
    schema = 'rureal-content-catalog-v1'; status = 'Failed'; error = $null
    project = $Project; engine = $EngineRoot; configuration = $Configuration; cookRequested = [bool] $Cook
    cases = [ordered] @{}; commands = [Collections.Generic.List[object]]::new(); sha256 = [ordered] @{}
}
try {
    $Rtk = (Get-Command rtk -CommandType Application -ErrorAction Stop).Source
    $Version = Get-Content -LiteralPath (Join-Path $EngineRoot 'Build/Build.version') -Raw | ConvertFrom-Json
    if ($Version.MajorVersion -ne 5 -or $Version.MinorVersion -ne 8) { throw 'Expected UE 5.8.' }
    $Report.engineVersion = $Version
    $Tools = @($Build, $Editor)
    if ($Cook) { $Tools += $Uat }
    foreach ($File in $Tools) { $null = Get-CatalogHash $File }
    $null = [IO.Directory]::CreateDirectory($LocalPlugin)
    foreach ($Name in 'Rureal.uplugin', 'Config', 'Resources', 'Source', 'Rust', 'Templates', 'Build') {
        Copy-CatalogSource (Join-Path $Plugin $Name) (Join-Path $LocalPlugin $Name)
    }
    $Report.consumerSourceSha256 = Get-CatalogHash (Join-Path $Rust 'xtask/tests/content_catalog_consumer.rs')
    $Tests = @('cargo', 'test', '--locked', '-p', 'xtask', '--test', 'content', '--test', 'content_catalogs', '--test', 'content_catalog_compile')
    $TestText = Invoke-CatalogTool (Join-Path $OutputDirectory 'host-tests.log') $Tests
    if ([regex]::Matches($TestText, '(?m)^test result: ok\. [1-9][0-9]* passed; 0 failed;').Count -ne 3) {
        throw 'Expected three nonempty passing host test suites in host-tests.log.'
    }
    $Scaffold = Join-Path $OutputDirectory 'scaffold'
    $null = Invoke-CatalogTool (Join-Path $OutputDirectory 'scaffold.log') @('cargo', 'xtask', 'new', '--game', $Target, '--destination', $Scaffold)
    # Keep the sample script workspace outside the UE project: no stage or DLL is required for this probe.
    [IO.File]::Move((Join-Path $Scaffold "$Target/$Target.uproject"), $Project)
    foreach ($Name in 'Source', 'Config') { [IO.Directory]::Move((Join-Path $Scaffold "$Target/$Name"), (Join-Path $HostRoot $Name)) }
    $null = [IO.Directory]::CreateDirectory((Join-Path $HostRoot 'Content'))
    $Config = Join-Path $HostRoot 'Config'
    $BuildArguments = @('cmd.exe', '/d', '/c', 'call', $Build, "${Target}Editor", 'Win64', 'Development', "-Project=$Project", '-WaitMutex', '-NoHotReloadFromIDE')
    $null = Invoke-CatalogTool (Join-Path $OutputDirectory 'build-editor.log') $BuildArguments
    foreach ($Name in @($CatalogPhases.Keys) + @('conflict-tag', 'conflict-channel', 'conflict-profile')) {
        Write-Host "Catalog case: $Name"
        $Case = [ordered] @{ status = 'Failed'; cook = 'NotRun'; probe = 'NotRun' }
        $Report.cases[$Name] = $Case
        $Directory = Join-Path $OutputDirectory $Name
        $null = [IO.Directory]::CreateDirectory($Directory)
        $Conflict = if ($Name.StartsWith('conflict-')) { $Name.Substring(9) } else { '' }
        $Phase = if ($Conflict) { 'delete' } else { $Name }
        New-CatalogConfig $Phase $Conflict $Directory
        foreach ($Ini in 'DefaultEngine.ini', 'DefaultGameplayTags.ini') {
            [IO.File]::Copy((Join-Path $Directory $Ini), (Join-Path $Config $Ini), $true)
        }
        Invoke-CatalogEditor $Directory $Conflict $Case
        if ($Conflict) { Assert-CatalogConflict $Directory $Conflict }
        else { $History[$Phase] = Get-CatalogLiveRows $Directory $Phase }
        Invoke-CatalogGeneration $Directory $Conflict
        if (!$Conflict) {
            $Case.plan = New-CatalogQueryPlan $Directory $Phase
            if ($Cook) { Invoke-CookedCatalog $Directory $Case.plan $Case }
        }
        foreach ($Ini in 'DefaultEngine.ini', 'DefaultGameplayTags.ini') {
            Assert-CatalogConfigPreserved (Join-Path $Directory $Ini) (Join-Path $Config $Ini)
        }
        $Case.status = 'Passed'
        if (!$Conflict) { $LastGood = $Directory }
    }
    $Report.status = 'Passed'
} catch {
    $Report.error = $_.Exception.Message
    throw
} finally {
    # Include raw inputs, modules, compiler/Editor/UAT logs and exact receipts, even on failure.
    $Folders = @($OutputDirectory) + @($Report.cases.Keys | ForEach-Object { Join-Path $OutputDirectory $_ })
    $Folders += Join-Path $OutputDirectory 'rename/retirement-control'
    foreach ($Code in 40..43) {
        $Folders += Join-Path $OutputDirectory "rename/failure-$Code"
    }
    foreach ($Folder in $Folders) {
        if (![IO.Directory]::Exists($Folder)) { continue }
        foreach ($File in Get-ChildItem -LiteralPath $Folder -File) {
            if ($File.Length -gt 0) {
                $Report.sha256[[IO.Path]::GetRelativePath($OutputDirectory, $File.FullName)] = Get-CatalogHash $File.FullName
            }
        }
    }
    $Path = Join-Path $OutputDirectory 'catalog-evidence.json'
    [IO.File]::WriteAllText("$Path.tmp", ($Report | ConvertTo-Json -Depth 12) + "`n")
    [IO.File]::Move("$Path.tmp", $Path)
    [IO.File]::WriteAllText("$Path.sha256", (Get-CatalogHash $Path) + "  catalog-evidence.json`n")
    Write-Host "Evidence: $Path"
}
# The evidence write is the success signal; a thrown failure above still exits nonzero.
exit 0
