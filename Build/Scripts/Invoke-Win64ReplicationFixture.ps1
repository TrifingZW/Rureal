#Requires -Version 7.0
<#
.SYNOPSIS
    Run the isolated UE Development Editor replication and delegate fixture.
.DESCRIPTION
    Uses prebuilt binaries only. See Win64ReplicationFixture.zh-CN.md for the
    build prerequisites, protocol, and interpretation of the retained evidence.
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory)] [string] $EditorExecutable,
    [Parameter(Mandatory)] [string] $FixtureDll,
    [string] $PluginDirectory = (Join-Path $PSScriptRoot "../.."),
    [ValidateRange(1024, 65535)] [int] $Port = 17777,
    [ValidateRange(10, 3600)] [int] $TimeoutSeconds = 360
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "RurealReleaseTargetMatrix.ps1")
. (Join-Path $PSScriptRoot "RurealReleaseTargetDeployment.ps1")

$ModuleName = "rureal_replication_fixture"
$ProjectName = "RurealReplicationFixture"
# The shared editor uses the code-free project name plus Editor. The network
# role changes callspace, not the executable target or its Cargo profile.
$FixtureTarget = Get-RurealReleaseTarget -ProjectName $ProjectName -Module $ModuleName -Platform Win64 -Architecture x86_64 -TargetType Editor -Configuration Development
$LogPrefix = "^(?:\[[^\]]*\]\s*)*LogRureal: (?:Log: |Display: )?"
$Marker = $LogPrefix + "RsReplicationFixture "

function Get-InputFile([string] $Path) {
    return (Get-RurealReleaseFile $Path).FullName
}

function Assert-X64Image([string] $Path, [bool] $ExpectDll) {
    # Win64 is also used by ARM64. Read headers only; the UE host owns DLL loading.
    $Stream = [IO.File]::OpenRead($Path)
    try {
        $Image = [System.Reflection.PortableExecutable.PEReader]::new($Stream)
        try {
            $Headers = $Image.PEHeaders
            if ($Headers.IsCoffOnly -or $Headers.IsDll -ne $ExpectDll -or
                $Headers.CoffHeader.Machine -ne [System.Reflection.PortableExecutable.Machine]::Amd64) {
                throw "Expected an AMD64 Windows image (DLL=$ExpectDll): $Path"
            }
        } finally { $Image.Dispose() }
    } finally { $Stream.Dispose() }
}

function Copy-FixtureTree([string] $Source, [string] $Destination) {
    $Folder = Get-Item -LiteralPath $Source -Force
    if ($Folder.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked directory: $Source" }
    $null = [IO.Directory]::CreateDirectory($Destination)
    foreach ($Item in Get-ChildItem -LiteralPath $Source -Force) {
        $Target = Join-Path $Destination $Item.Name
        if ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked plugin item: $Item" }
        if ($Item.PSIsContainer) { Copy-FixtureTree $Item.FullName $Target }
        else { [IO.File]::Copy($Item.FullName, $Target) }
    }
}

function New-FixtureProject([string] $Label) {
    $Root = Join-Path $RunDir $Label
    $Local = Join-Path $Root "Plugins/Rureal"
    $Bin = Join-Path $Local "Binaries/Win64"
    $Runtime = Join-Path $Root $FixtureTarget.runtimeRelative
    if ((Join-Path $Root "D").Length -gt 119) { throw "Use a shorter TEMP path for UE DDC" }
    foreach ($Path in $Bin, $Runtime, (Join-Path $Root "Config"), (Join-Path $Root "Content"), (Join-Path $Root "User")) {
        $null = [IO.Directory]::CreateDirectory($Path)
    }
    [IO.File]::Copy($Descriptor, (Join-Path $Local "Rureal.uplugin"))
    foreach ($File in $PluginFiles) {
        [IO.File]::Copy($File, (Join-Path $Bin ([IO.Path]::GetFileName($File))))
    }
    foreach ($Name in "Config", "Content", "Resources") {
        $Source = Join-Path $PluginDirectory $Name
        if (Test-Path -LiteralPath $Source -PathType Container) {
            Copy-FixtureTree $Source (Join-Path $Local $Name)
        }
    }
    @{
        FileVersion = 3
        Plugins = @(@{ Name = "Rureal"; Enabled = $true })
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Root "$ProjectName.uproject")
    @(
        "[RurealIsolatedDDC]"
        "Root=(Type=KeyLength, Length=120, Inner=Local)"
        "Local=(Type=FileSystem, ReadOnly=false, Path=%GAMEDIR%D)"
        "[/Script/OnlineSubsystemUtils.IpNetDriver]"
        "MaxPortCountToTry=0"
    ) | Set-Content -LiteralPath (Join-Path $Root "Config/DefaultEngine.ini")
    $Library = Join-Path $Runtime $LibraryName
    $ManifestPath = Join-Path $Runtime $FixtureTarget.manifestName
    [IO.File]::Copy($FixtureDll, $Library)
    $StagedDigest = Get-RurealReleaseDigest $Library
    if ($StagedDigest -cne $Report.sha256) { throw "Fixture changed during staging: $Label" }
    # Publish only after the bytes match. This standalone crate has no UHT corpus or UBT receipt.
    [ordered]@{
        schemaVersion = 2; name = $ModuleName; library = $LibraryName
        libraryHash = "sha256:$StagedDigest"; priority = 100
        unloadable = $true; dependencies = @(); identity = $Report.manifestIdentity
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $ManifestPath -Encoding utf8NoBOM
    $Report.deployments[$Label] = [ordered]@{
        library = $Library; librarySha256 = $StagedDigest
        manifest = $ManifestPath; manifestSha256 = Get-RurealReleaseDigest $ManifestPath
    }
    return $Root
}

function Start-Peer([string] $Label, [string] $Mode) {
    $Root = $Projects[$Label]
    $Log = Join-Path $Root "Peer.log"
    # UE parses its raw command line: quote the value, not the whole switch.
    $Q = [char]34
    $Arguments = @(
        "{0}{1}{0}" -f $Q, (Join-Path $Root "$ProjectName.uproject")
        $Mode
        "-unattended -nullrhi -nosound -nosplash -nop4 -NoLiveCoding -NoCompile -NoCompileEditor -NoHotReload -NoCrashReportClient"
        "-ddc=RurealIsolatedDDC -NoZenAutoLaunch -forcelogflush -nosteam -MULTIHOME=127.0.0.1"
        "-userdir={0}{1}{0}" -f $Q, (Join-Path $Root "User")
        "-abslog={0}{1}{0}" -f $Q, $Log
        "-RurealNetworkFixture=$RunId -RurealReplicationAuto -ExecCmds=rureal.ReplicationFixture"
    ) -join " "
    $Info = [Diagnostics.ProcessStartInfo]::new($EditorExecutable, $Arguments)
    $Info.WorkingDirectory = $Root
    $Info.UseShellExecute = $false
    $Info.Environment["UE_SKIP_UBT_SDK_SETUP"] = "1"
    $Process = [Diagnostics.Process]::Start($Info)
    $Processes[$Label] = $Process
    $Report.peers[$Label] = [ordered]@{ pid = $Process.Id; log = $Log; arguments = $Arguments; exitCode = $null }
}

# The endpoint reports deltas in multicast A/B, singlecast A/B order. Phase 1
# intentionally mutates only the server; identical transcripts are not valid.
function Read-PeerEvidence([string] $Label) {
    $Peer = $Report.peers[$Label]
    $Deployment = $Report.deployments[$Label]
    if ((Get-RurealReleaseDigest $Deployment.library) -cne $Deployment.librarySha256 -or
        (Get-RurealReleaseDigest $Deployment.manifest) -cne $Deployment.manifestSha256) {
        throw "Staged files changed during the run: $Label"
    }
    $LoadPattern = $LogPrefix + "Rureal module loaded: " + [regex]::Escape($ModuleName) + " \((.+)\)\.\s*$"
    $IsServer = $Label -ceq "Server"
    $Role = if ($IsServer) { "Server" } else { "Client" }
    $ProcessId = $Peer.pid
    $Lower = $Role.ToLowerInvariant()
    $Rows = @{}
    $Identity = @{}
    $LocalActorIds = @{}
    $Owner = 0
    $Loaded = $false
    $Ready = $false
    $Passed = $false
    $Pattern = "^(LOCAL|REMOTE) probe=([12]) ticket=([1-6]) (run=([a-f0-9]{32}) pid=([1-9][0-9]*) role=(Server|Client) actor=(\S+) id=([1-9][0-9]*) phase=([0-5]) passed=1 owner=([1-9][0-9]*) single=([1-9][0-9]*) a=([1-9][0-9]*) b=([1-9][0-9]*) .+ delta=([01],[01],[01],[01]))$"
    foreach ($Line in [IO.File]::ReadLines($Peer.log)) {
        if ($Line -cmatch ($LogPrefix + "Rureal module loaded: ")) {
            $Record = [regex]::Match($Line, $LoadPattern)
            $Observed = $Record.Groups[1].Value
            if ($Loaded -or !$Record.Success -or ![IO.Path]::IsPathFullyQualified($Observed) -or
                ![string]::Equals([IO.Path]::GetFullPath($Observed), [IO.Path]::GetFullPath($Deployment.library), [StringComparison]::OrdinalIgnoreCase)) {
                throw "Unexpected runtime module in $Label"
            }
            $Peer["loadedLibrary"] = $Observed
            $Loaded = $true
        }
        if ($Line -cmatch "LogRureal: .*RsReplicationFixture FAIL|Fatal error:|Assertion failed:") {
            throw "$Label reported failure: $Line"
        }
        if ($Line -cnotmatch $Marker) { continue }
        $Event = ($Line -creplace $Marker, "").TrimEnd()
        if (!$Loaded -or $Passed) { throw "Out-of-order fixture event in $Label : $Event" }
        if ($Event -ceq "READY role=$Lower run=$RunId pid=$ProcessId") {
            if ($Ready) { throw "Duplicate READY in $Label" }
            $Ready = $true
            continue
        }
        if (!$Ready) { throw "Missing or wrong READY in $Label" }
        if ($Event -ceq "PASS role=$Lower owner=$Owner rounds=3 receipts=6 run=$RunId pid=$ProcessId") {
            $Passed = $true
            continue
        }
        if ($Event -cnotmatch $Pattern) { throw "Malformed fixture event in $Label : $Event" }
        $Fields = $Matches
        $Kind, $Probe, $Ticket, $Detail = $Fields[1], [int]$Fields[2], [int]$Fields[3], $Fields[4]
        $Phase = $Ticket - 1
        $Local = $Kind -ceq "LOCAL"
        $ExpectedRole = if ($Local) { $Role } else { "Client" }
        $Key = "$Kind/$Probe/$Ticket"
        if ($Fields[5] -cne $RunId -or $Fields[7] -cne $ExpectedRole -or [int]$Fields[10] -ne $Phase -or
            ($Local -and [long]$Fields[6] -ne $ProcessId) -or (!$Local -and !$IsServer) -or
            $Rows.ContainsKey($Key) -or ($Phase -gt 0 -and !$Rows.ContainsKey("$Kind/$Probe/$Phase")) -or
            (!$Local -and !$Rows.ContainsKey("LOCAL/$Probe/$Ticket"))) {
            throw "Foreign, duplicate or out-of-order receipt in $Label : $Event"
        }
        if (!$IsServer) {
            if ($Owner -ne 0 -and $Owner -ne $Probe) { throw "Owner changed in $Label" }
            $Owner = $Probe
        }
        $Endpoint = "$Kind/$Probe"
        $Stable = $Fields[6,8,9,11,12,13,14] -join "/"
        if ($Phase -eq 0) {
            $Identity[$Endpoint] = $Stable
            if ($Local) { $LocalActorIds[$Probe] = $Fields[9] }
        }
        $Delta = if ($Phase -ge 4) { "0,0,0,0" }
            elseif ($ExpectedRole -ceq "Server" -and $Phase -ge 1) { "0,1,0,1" }
            elseif ($ExpectedRole -ceq "Client" -and $Phase -ge 2) { "1,0,0,1" }
            else { "1,1,1,0" }
        if ($Stable -cne $Identity[$Endpoint] -or $Fields[15] -cne $Delta) {
            throw "Endpoint changed or wrong delegate delta in $Label : $Event"
        }
        $Rows[$Key] = $Detail
    }
    $Expected = if ($IsServer) { 24 } else { 6 }
    if (!$Passed -or $Rows.Count -ne $Expected -or
        ($IsServer -and $LocalActorIds[1] -ceq $LocalActorIds[2])) {
        throw "Incomplete or aliased endpoint evidence in $Label"
    }
    $Peer["owner"] = $Owner
    return $Rows
}

function Wait-Fixture([string] $Stage) {
    $Ready = $Marker + "READY role=server run=$RunId pid=" + $Processes.Server.Id + "\s*$"
    while ($Clock.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        foreach ($Label in $Processes.Keys) {
            $Child = $Processes[$Label]
            if ($Child.HasExited -and ($Child.ExitCode -ne 0 -or ($Label -eq "Server" -and $Stage -ne "Release"))) {
                throw ("Unexpected exit of $Label at $Stage with code {0}" -f $Child.ExitCode)
            }
        }
        if ($Stage -eq "Listen") {
            $Log = $Report.peers.Server.log
            if (Test-Path -LiteralPath $Log -PathType Leaf) {
                $Stream = [IO.File]::Open($Log, "Open", "Read", "ReadWrite")
                try {
                    $Reader = [IO.StreamReader]::new($Stream)
                    try {
                        while ($null -ne ($Line = $Reader.ReadLine())) {
                            if ($Line -cmatch $Ready) { return }
                            if ($Line -cmatch "RsReplicationFixture FAIL") { throw $Line }
                        }
                    } finally { $Reader.Dispose() }
                } finally { $Stream.Dispose() }
            }
        } elseif ($Stage -eq "Clients") {
            if ($Processes.ClientA.HasExited -and $Processes.ClientB.HasExited) { return }
        } elseif ($Processes.Server.HasExited) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "Timeout after $TimeoutSeconds seconds at $Stage"
}

if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne "X64") {
    throw "This fixture requires x64 PowerShell on Windows."
}
$EditorExecutable = Get-InputFile $EditorExecutable
$Editor = [IO.FileInfo]::new($EditorExecutable)
if ($Editor.Name -notin @("UnrealEditor-Cmd.exe", "UnrealEditor.exe") -or $Editor.Directory.Name -ne "Win64") {
    throw "Supply the Win64 Development Editor executable."
}
$Artifact = Get-RurealReleaseFile $FixtureDll
$CargoName = "{0}.{1}" -f $FixtureTarget.libraryStem, $FixtureTarget.libraryExtension
if ($Artifact.Name -cne $CargoName -or $Artifact.Directory.Name -cne $FixtureTarget.profile -or
    !$Artifact.Directory.Parent -or $Artifact.Directory.Parent.Name -cne $FixtureTarget.targetTriple) {
    throw ("Expected Cargo output <target-dir>/{0}/{1}/{2}" -f $FixtureTarget.targetTriple, $FixtureTarget.profile, $CargoName)
}
$FixtureDll = $Artifact.FullName
Assert-X64Image $EditorExecutable $false
Assert-X64Image $FixtureDll $true
$Digest = Get-RurealReleaseDigest $FixtureDll
$LibraryName = "{0}-{1}.{2}" -f $FixtureTarget.libraryStem, $Digest.Substring(0, 16), $FixtureTarget.libraryExtension
$PluginDirectory = (Get-Item -LiteralPath $PluginDirectory -Force).FullName
$Descriptor = Get-InputFile (Join-Path $PluginDirectory "Rureal.uplugin")
$Bin = Join-Path $PluginDirectory "Binaries/Win64"
$Manifest = Get-InputFile (Join-Path $Bin "UnrealEditor.modules")
$EditorManifest = Get-InputFile (Join-Path $Editor.DirectoryName "UnrealEditor.modules")
$PluginInfo = Get-Content -LiteralPath $Manifest -Raw | ConvertFrom-Json -AsHashtable
$EditorInfo = Get-Content -LiteralPath $EditorManifest -Raw | ConvertFrom-Json -AsHashtable
if (!$PluginInfo.BuildId -or $PluginInfo.BuildId -cne $EditorInfo.BuildId) { throw "Editor/plugin BuildId mismatch" }
$PluginFiles = @($Manifest)
foreach ($Name in "Rureal", "RurealBinds", "RurealUtilities", "RurealEditor", "RurealAsyncBlueprint") {
    $Dll = "UnrealEditor-$Name.dll"
    if ($PluginInfo.Modules[$Name] -cne $Dll) { throw "Missing or hot-reload module: $Name" }
    $PluginFiles += Get-InputFile (Join-Path $Bin $Dll)
}
foreach ($File in $PluginFiles) {
    if ([IO.Path]::GetExtension($File) -ieq ".dll") { Assert-X64Image $File $true }
}

$RunId = [guid]::NewGuid().ToString("N")
$RunDir = Join-Path ([IO.Path]::GetTempPath()) "RR-$RunId"
$null = New-Item -ItemType Directory -Path $RunDir
Write-Host "Evidence: $RunDir"
$Processes = @{}
$Projects = @{}
$Report = [ordered]@{
    schemaVersion = 1; run = $RunId; status = "Failed"; error = $null
    editor = $EditorExecutable; plugin = $PluginDirectory; buildId = $PluginInfo.BuildId
    fixture = $FixtureDll; sha256 = $Digest; deployments = @{}
    manifestIdentity = [ordered]@{
        module = $ModuleName; platform = $FixtureTarget.platform; arch = $FixtureTarget.architecture
        targetName = $FixtureTarget.target; targetType = $FixtureTarget.targetType
        configuration = $FixtureTarget.configuration; targetTriple = $FixtureTarget.targetTriple
        profile = $FixtureTarget.profile; ueBuildId = $EditorInfo.BuildId
    }
    port = $Port; timeoutSeconds = $TimeoutSeconds; peers = @{}; pairs = @()
}
try {
    foreach ($Label in "Server", "ClientA", "ClientB") { $Projects[$Label] = New-FixtureProject $Label }
    $Clock = [Diagnostics.Stopwatch]::StartNew()
    Start-Peer Server "/Engine/Maps/Entry -server -port=$Port"
    Wait-Fixture Listen
    Start-Peer ClientA "127.0.0.1:$Port -game"
    Start-Peer ClientB "127.0.0.1:$Port -game"
    if (@($Processes.Values | ForEach-Object { $_.Id } | Sort-Object -Unique).Count -ne 3) {
        throw "Expected three distinct peer processes"
    }
    Wait-Fixture Clients
    $Clients = @{}
    foreach ($Label in "ClientA", "ClientB") {
        $Rows = Read-PeerEvidence $Label
        $Probe = $Report.peers[$Label].owner
        if ($Probe -notin 1,2 -or $Clients.ContainsKey($Probe)) { throw "Expected distinct owners" }
        $Clients[$Probe] = $Rows
    }
    [IO.File]::WriteAllText((Join-Path $Projects.Server "$RunId.release"), $RunId)
    Wait-Fixture Release
    $Server = Read-PeerEvidence Server
    foreach ($Ticket in 1..6) {
        foreach ($Probe in 1,2) {
            $Client = $Clients[$Probe]["LOCAL/$Probe/$Ticket"]
            $Remote = $Server["REMOTE/$Probe/$Ticket"]
            if (!$Client -or !$Remote -or ![string]::Equals($Client, $Remote, [StringComparison]::Ordinal)) {
                throw "RPC receipt mismatch for probe $Probe ticket $Ticket"
            }
            $Report.pairs += [ordered]@{
                probe = $Probe; phase = $Ticket - 1; ticket = $Ticket
                client = $Client; received = $Remote; server = $Server["LOCAL/$Probe/$Ticket"]
            }
        }
    }
    $Report.status = "Passed"
} catch {
    $Report.error = $_.Exception.Message
} finally {
    foreach ($Label in $Processes.Keys) {
        $Child = $Processes[$Label]
        try {
            if (!$Child.HasExited) {
                try { $Child.Kill($true) } catch [InvalidOperationException] { if (!$Child.HasExited) { throw } }
                if (!$Child.WaitForExit(5000)) { throw "Could not stop $Label" }
            }
            $Report.peers[$Label].exitCode = $Child.ExitCode
            if ($Child.ExitCode -ne 0) { throw "Nonzero exit of $Label" }
        } catch {
            $Report.status = "Failed"
            $Report.error = "{0} {1}" -f $Report.error, $_.Exception.Message
        } finally { $Child.Dispose() }
    }
    $Report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $RunDir "result.json")
}
if ($Report.status -ne "Passed") { throw $Report.error }
Write-Host "Passed: $RunId (three peers, two replicated actors, twelve paired delegate receipts)"
