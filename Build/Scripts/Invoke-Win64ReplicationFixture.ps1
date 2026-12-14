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
    [Parameter(Mandatory)]
    [ValidateSet("Delivery", "Validation", "Conditions", "Loss", "Disconnect", "ComponentSubobjects", "DeclaredRpc")]
    [string] $Scenario,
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
        "-RurealNetworkFixture=$RunId -RurealNetworkScenario=$Scenario -RurealReplicationAuto -ExecCmds=rureal.ReplicationFixture"
    ) -join " "
    $Info = [Diagnostics.ProcessStartInfo]::new($EditorExecutable, $Arguments)
    $Info.WorkingDirectory = $Root
    $Info.UseShellExecute = $false
    $Info.Environment["UE_SKIP_UBT_SDK_SETUP"] = "1"
    $Process = [Diagnostics.Process]::Start($Info)
    $Processes[$Label] = $Process
    $Report.peers[$Label] = [ordered]@{ pid = $Process.Id; log = $Log; arguments = $Arguments; exitCode = $null }
}

# The fixture emits one scenario per process. Receipts are paired by probe and step;
# a client check string is only evidence when the server logged the identical detail.
$ScenarioSteps = @{
    Delivery = 2; Validation = 2; Conditions = 5; Loss = 2; Disconnect = 2; ComponentSubobjects = 2; DeclaredRpc = 2
}

function Get-CheckMap([string] $Check) {
    $Map = @{}
    foreach ($Token in $Check.Split(";")) {
        $Pair = $Token.Split("=", 2)
        if ($Pair.Count -eq 1) {
            if ($Map.ContainsKey($Token)) { throw "Malformed fixture check token: $Token" }
            $Map[$Token] = ""
            continue
        }
        if ($Map.ContainsKey($Pair[0])) { throw "Malformed fixture check token: $Token" }
        $Map[$Pair[0]] = $Pair[1]
    }
    return $Map
}

function Assert-CheckValue([hashtable] $Map, [string] $Key, [string] $Expected, [string] $Context) {
    if (!$Map.ContainsKey($Key) -or $Map[$Key] -cne $Expected) {
        throw "$Context expected $Key=$Expected, observed $($Map[$Key])"
    }
}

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
    $Lower = $Role.ToLowerInvariant()
    $ProcessId = $Peer.pid
    $Local = @{}
    $Receipt = @{}
    $Remote = @{}
    $Pass = $null
    $Owner = 0
    $Loaded = $false
    $Ready = $false
    $Steps = $ScenarioSteps[$Scenario]
    $ReadyPattern = '^READY role=' + $Lower + ' scenario=' + [regex]::Escape($Scenario) + ' run=' + $RunId + ' pid=' + $ProcessId + '$'
    $LocalPattern = '^LOCAL role=' + $Lower + ' probe=([0-9]+) step=([0-9]+) check=(\S+)$'
    $DetailPattern = '^run=([0-9a-f]{32}) pid=([1-9][0-9]*) role=Client actor=(\S+) id=([1-9][0-9]*) phase=([0-9]+) passed=1 check=(\S+) delta=([01],[01],[01],[01])$'
    $ReceiptPattern = '^RECEIPT role=client probe=([12]) step=([0-9]+) detail=(.*)$'
    $RemotePattern = '^REMOTE probe=([12]) step=([0-9]+) detail=(.*)$'
    $PassPattern = '^PASS role=' + $Lower + ' scenario=' + [regex]::Escape($Scenario) + ' checks=([0-9]+) run=' + $RunId + ' pid=' + $ProcessId + '(.*)$'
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
        if (!$Loaded -or $Pass) { throw "Out-of-order fixture event in $Label : $Event" }
        if ($Event -cmatch $ReadyPattern) {
            if ($Ready) { throw "Duplicate READY in $Label" }
            $Ready = $true
            continue
        }
        if (!$Ready) { throw "Missing or wrong READY in $Label" }
        if ($Event -cmatch $PassPattern) {
            $Pass = [ordered]@{ checks = [int]$Matches[1]; extra = $Matches[2] }
            continue
        }
        if ($Event -cmatch $LocalPattern) {
            $Probe, $Step, $Check = [int]$Matches[1], [int]$Matches[2], $Matches[3]
            $Key = "$Probe/$Step"
            if ($Local.ContainsKey($Key)) { throw "Duplicate LOCAL check in $Label : $Key" }
            $null = Get-CheckMap $Check
            $Local[$Key] = $Check
            continue
        }
        if ($Event -cmatch $ReceiptPattern) {
            if ($IsServer) { throw "Client receipt in the server log: $Event" }
            $Probe, $Step, $Detail = [int]$Matches[1], [int]$Matches[2], $Matches[3]
            if ($Receipt.ContainsKey($Step)) { throw "Duplicate receipt step in $Label : $Step" }
            $Record = [regex]::Match($Detail, $DetailPattern)
            if (!$Record.Success -or [int]$Record.Groups[5].Value -ne ($Step - 1) -or
                [long]$Record.Groups[2].Value -ne $ProcessId -or $Record.Groups[1].Value -cne $RunId) {
                throw "Malformed or foreign receipt in $Label : $Detail"
            }
            $Receipt[$Step] = $Detail
            if ($Owner -ne 0 -and $Owner -ne $Probe) { throw "Client receipts changed probe in $Label" }
            $Owner = $Probe
            continue
        }
        if ($Event -cmatch $RemotePattern) {
            if (!$IsServer) { throw "Remote receipt outside the server log: $Event" }
            $Probe, $Step, $Detail = [int]$Matches[1], [int]$Matches[2], $Matches[3]
            $Key = "$Probe/$Step"
            if ($Remote.ContainsKey($Key)) { throw "Duplicate REMOTE receipt in $Label : $Key" }
            if (![regex]::IsMatch($Detail, $DetailPattern)) { throw "Malformed REMOTE receipt in $Label : $Detail" }
            $Remote[$Key] = $Detail
            continue
        }
        throw "Malformed fixture event in $Label : $Event"
    }
    if (!$Pass -or !$Ready) { throw "Missing READY or PASS in $Label" }
    if (!$IsServer) {
        if ($Receipt.Count -eq 0) { throw "No client receipt in $Label" }
        if ($Local.Keys.Count -eq 0) { throw "No client check in $Label" }
        $ExpectedLocal = if ($Scenario -ceq "Disconnect" -and $Owner -eq 2) { 1 } else { $Steps }
        # A connection whose WithValidation receipt is rejected stops after its one valid step-1 receipt.
        if ($Scenario -ceq "Validation" -and $Owner -eq 1) { $ExpectedLocal = 1 }
        if ($Receipt.Count -ne $ExpectedLocal) { throw "Unexpected receipt count in $Label" }
        if ($Scenario -ceq "Validation" -and $Owner -eq 1 -and $Receipt.ContainsKey(2)) {
            throw "Rejected client sent a receipt after the validation failure in $Label"
        }
        foreach ($Step in 1..$Receipt.Count) {
            if (!$Receipt.ContainsKey($Step)) { throw "Client steps are not contiguous in $Label" }
            if (!$Local.ContainsKey("$Owner/$Step")) { throw "Client check is missing step $Step in $Label" }
        }
        foreach ($Key in $Local.Keys) {
            if ($Key -cnotmatch "^$Owner/[0-9]+$") { throw "Client check uses a foreign probe in $Label : $Key" }
        }
    }
    $Peer["owner"] = $Owner
    return [ordered]@{
        label = $Label; role = $Lower; owner = $Owner; local = $Local; receipt = $Receipt; remote = $Remote; pass = $Pass
    }
}

function Assert-ScenarioEvidence([hashtable] $Clients, [hashtable] $Server) {
    $Steps = $ScenarioSteps[$Scenario]
    $ExpectedServerRemote = if ($Scenario -ceq "Disconnect" -or $Scenario -ceq "Validation") { 3 } else { 2 * $Steps }
    if ($Server.remote.Count -ne $ExpectedServerRemote) {
        throw "Server expected $ExpectedServerRemote paired receipts, observed $($Server.remote.Count)"
    }
    foreach ($Label in $Clients.Keys) {
        $Evidence = $Clients[$Label]
        $Owner = $Evidence.owner
        $ExpectedClientChecks = $Evidence.receipt.Count
        if ($Scenario -ceq "Disconnect" -and $Owner -eq 2) { ++$ExpectedClientChecks }
        if ($Scenario -ceq "Validation" -and $Owner -eq 1) { ++$ExpectedClientChecks }
        if ($Evidence.pass.checks -ne $ExpectedClientChecks) {
            throw "Client $Label reported $($Evidence.pass.checks) checks, expected $ExpectedClientChecks"
        }
        foreach ($Step in $Evidence.receipt.Keys) {
            $Key = "$Owner/$Step"
            if (!$Server.remote.ContainsKey($Key)) { throw "Server is missing probe $Owner step $Step" }
            if (![string]::Equals($Evidence.receipt[$Step], $Server.remote[$Key], [StringComparison]::Ordinal)) {
                throw "Receipt mismatch for probe $Owner step $Step"
            }
        }
        foreach ($Step in 1..($Evidence.receipt.Count)) {
            $Check = $Evidence.local["$Owner/$Step"]
            if (!$Check) { throw "Client $Label is missing step $Step" }
            $Map = Get-CheckMap $Check
            switch ($Scenario) {
                "Delivery" { Assert-DeliveryCheck $Map $Owner $Step "$Label step $Step" }
                "Loss" { Assert-LossCheck $Map $Owner $Step "$Label step $Step" }
                "DeclaredRpc" { Assert-DeclaredRpcCheck $Map $Owner $Step "$Label step $Step" }
                "Validation" {
                    if ($Step -eq 1) {
                        Assert-CheckValue $Map "owner" ([string]$Owner) "$Label step 1"
                        Assert-CheckValue $Map "valid" "1" "$Label step 1"
                        $Invalid = if ($Owner -eq 1) { "sent" } else { "none" }
                        Assert-CheckValue $Map "invalid" $Invalid "$Label step 1"
                    } else {
                        Assert-CheckValue $Map "survivor" "1" "$Label step 2"
                        Assert-CheckValue $Map "c2" "1" "$Label step 2"
                        Assert-CheckValue $Map "m2" "1" "$Label step 2"
                        Assert-CheckValue $Map "p2" "201" "$Label step 2"
                    }
                }
                "Conditions" { Assert-ConditionsCheck $Map $Owner $Step "$Label step $Step" }
                "ComponentSubobjects" {
                    $Token = if ($Step -eq 1) { 1 } else { 2 }
                    Assert-CheckValue $Map "sub1" ([string](100 + $Token)) "$Label step $Step"
                    Assert-CheckValue $Map "sub2" ([string](200 + $Token)) "$Label step $Step"
                }
                "Disconnect" {
                    if ($Owner -eq 2) {
                        if (!$Evidence.pass.extra.Contains("disconnected=1 reason=RUREAL_DISCONNECT_$RunId")) {
                            throw "Disconnected client did not report the expected reason"
                        }
                    } elseif ($Step -eq 2) {
                        Assert-CheckValue $Map "survivor" "1" "$Label step 2"
                    }
                }
            }
        }
        if ($Scenario -ceq "Validation" -and $Owner -eq 1) {
            $Disconnect = $Evidence.local["1/2"]
            if (!$Disconnect) { throw "Rejected client $Label did not record its step 2 disconnect evidence" }
            $Map = Get-CheckMap $Disconnect
            Assert-CheckValue $Map "disconnected" "1" "$Label step 2"
            Assert-CheckValue $Map "reason" "validation" "$Label step 2"
            if (!$Evidence.pass.extra.Contains("disconnected=1 reason=validation")) {
                throw "Rejected client $Label did not report the validation disconnect"
            }
        }
    }
    if ($Scenario -ceq "Validation") {
        if ($Server.local.Count -ne 4) { throw "Server recorded $($Server.local.Count) local checks, expected 4" }
        foreach ($Key in "1/1", "2/1", "2/2", "0/2") {
            if (!$Server.local.ContainsKey($Key)) { throw "Server is missing its local check $Key" }
        }
        foreach ($Key in $Server.remote.Keys) {
            if ($Key -cnotin @("1/1", "2/1", "2/2")) { throw "Server paired an unexpected receipt $Key" }
        }
    } else {
        foreach ($Probe in 1, 2) {
            for ($Step = 1; $Step -le $Steps; $Step++) {
                if (!$Server.local.ContainsKey("$Probe/$Step")) {
                    throw "Server is missing its local check for probe $Probe step $Step"
                }
            }
        }
    }
    if ($Scenario -ceq "Validation") {
        $RejectedFirst = Get-CheckMap $Server.local["1/1"]
        Assert-CheckValue $RejectedFirst "receipts" "1" "Server probe 1 step 1"
        Assert-CheckValue $RejectedFirst "payload" "101" "Server probe 1 step 1"
        Assert-CheckValue $RejectedFirst "invalid" "0" "Server probe 1 step 1"
        $SurvivorFirst = Get-CheckMap $Server.local["2/1"]
        Assert-CheckValue $SurvivorFirst "receipts" "1" "Server probe 2 step 1"
        Assert-CheckValue $SurvivorFirst "payload" "201" "Server probe 2 step 1"
        Assert-CheckValue $SurvivorFirst "invalid" "0" "Server probe 2 step 1"
        $SurvivorSecond = Get-CheckMap $Server.local["2/2"]
        Assert-CheckValue $SurvivorSecond "receipts" "2" "Server probe 2 step 2"
        Assert-CheckValue $SurvivorSecond "payload" "202" "Server probe 2 step 2"
        Assert-CheckValue $SurvivorSecond "multicast" "1" "Server probe 2 step 2"
        Assert-CheckValue $SurvivorSecond "mcastPayload" "201" "Server probe 2 step 2"
        Assert-CheckValue $SurvivorSecond "invalid" "0" "Server probe 2 step 2"
        $Rejection = Get-CheckMap $Server.local["0/2"]
        Assert-CheckValue $Rejection "rejected" "1" "Server rejection evidence"
        Assert-CheckValue $Rejection "invalid_receipts" "1" "Server rejection evidence"
        Assert-CheckValue $Rejection "survivor" "1" "Server rejection evidence"
        $ServerLog = [IO.File]::ReadAllText($Report.peers.Server.log)
        if ($ServerLog -cnotmatch [regex]::Escape("Rureal RPC 'Receipt' failed validation")) {
            throw "Server log does not record the rejected WithValidation receipt"
        }
        if ($ServerLog -cnotmatch [regex]::Escape("ObjectReplicatorReceivedBunchFail")) {
            throw "Server log does not record UE closing the rejected connection"
        }
        if ($ServerLog -cmatch [regex]::Escape("validation;probe=1;receipts=2")) {
            throw "The rejected probe recorded a second receipt"
        }
        if (!$Server.pass.extra.Contains("rejected=1 invalid_receipts=1 survivor=1")) {
            throw "Server did not report the rejection evidence"
        }
        $RejectedClient = @($Clients.Values | Where-Object { $_.owner -eq 1 })
        if ($RejectedClient.Count -ne 1) { throw "Expected exactly one rejected client" }
        $ClientLog = [IO.File]::ReadAllText($Report.peers[$RejectedClient[0].label].log)
        if ($ClientLog -cnotmatch [regex]::Escape("ObjectReplicatorReceivedBunchFail") -or
            $ClientLog -cnotmatch [regex]::Escape("ConnectionLost")) {
            throw "Rejected client did not observe the UE connection close"
        }
    }
    $ExpectedServerChecks = if ($Scenario -ceq "Disconnect" -or $Scenario -ceq "Validation") { 4 } else { 2 * $Steps }
    if ($Server.pass.checks -ne $ExpectedServerChecks) {
        throw "Server reported $($Server.pass.checks) checks, expected $ExpectedServerChecks"
    }
    if ($Scenario -ceq "Disconnect") {
        $Disconnected = @($Clients.Values | Where-Object { $_.owner -eq 2 })
        if ($Disconnected.Count -ne 1 -or !$Disconnected[0].pass.extra.Contains("disconnected=1")) {
            throw "Expected exactly one disconnected client"
        }
        $Log = $Report.peers[$Disconnected[0].label].log
        $ClientLog = [IO.File]::ReadAllText($Log)
        if ($ClientLog -cnotmatch [regex]::Escape("NMT_CloseReason") -or
            $ClientLog -cnotmatch [regex]::Escape("RUREAL_DISCONNECT_$RunId")) {
            throw "Client log does not contain the explicit close reason"
        }
        if (!$Server.pass.extra.Contains("closed=1 remaining=1 reason=RUREAL_DISCONNECT_$RunId")) {
            throw "Server did not report the explicit close result"
        }
    }
    if ($Scenario -ceq "Loss") {
        $Text = [IO.File]::ReadAllText($Report.peers.Server.log)
        if ($Text -cnotmatch [regex]::Escape("check=loss;window=1;pktloss=100") -or
            $Text -cnotmatch [regex]::Escape("check=loss;reset=1;pktloss=0")) {
            throw "Loss scenario did not open and close the emulated loss window"
        }
    }
}

function Assert-DeliveryCheck([hashtable] $Map, [int] $Owner, [int] $Step, [string] $Context) {
    if ($Step -eq 1) {
        Assert-CheckValue $Map "owner" ([string]$Owner) $Context
        foreach ($Key in "c1", "c2", "m1", "m2") { Assert-CheckValue $Map $Key "0" $Context }
        return
    }
    $C1 = if ($Owner -eq 1) { "1" } else { "0" }
    $C2 = if ($Owner -eq 2) { "1" } else { "0" }
    Assert-CheckValue $Map "c1" $C1 $Context
    Assert-CheckValue $Map "c2" $C2 $Context
    foreach ($Key in "m1", "m2") { Assert-CheckValue $Map $Key "1" $Context }
    Assert-CheckValue $Map "p1" "101" $Context
    Assert-CheckValue $Map "p2" "201" $Context
}

function Assert-LossCheck([hashtable] $Map, [int] $Owner, [int] $Step, [string] $Context) {
    Assert-DeliveryCheck $Map $Owner $Step $Context
    if ($Step -eq 2) { Assert-CheckValue $Map "pktloss" "1" $Context }
}

function Assert-DeclaredRpcCheck([hashtable] $Map, [int] $Owner, [int] $Step, [string] $Context) {
    foreach ($Key in "rpc", "reliable", "input_only") {
        $Expected = if ($Key -eq "rpc") { "ReceiveOwner" } else { "1" }
        Assert-CheckValue $Map $Key $Expected $Context
    }
    Assert-DeliveryCheck $Map $Owner $Step $Context
}

function Assert-ConditionsCheck([hashtable] $Map, [int] $Owner, [int] $Step, [string] $Context) {
    $Round = [Math]::Min([int][Math]::Floor(($Step + 1) / 2), 3)
    $OwnerToken = if ($Step -eq 4) { 9 } else { 0 }
    $First1 = if ($Round -ge 1) { 1000 + 10 + 1 } else { 0 }
    $Second1 = if ($Round -ge 2) { 1000 + 20 + 2 } else { 0 }
    $First2 = if ($Round -ge 2) { 2000 + 20 + 1 } else { 0 }
    $Second2 = if ($Round -ge 1) { 2000 + 10 + 2 } else { 0 }
    $Token = if ($OwnerToken -gt 0) { $OwnerToken } else { $Round }
    $Owner1 = if ($Owner -eq 1) { 100 + $Token } else { 0 }
    $Owner2 = if ($Owner -eq 2) { 200 + $Token } else { 0 }
    Assert-CheckValue $Map "round" ([string]$Round) $Context
    Assert-CheckValue $Map "f1" ([string]$First1) $Context
    Assert-CheckValue $Map "s1" ([string]$Second1) $Context
    Assert-CheckValue $Map "n1" ([string]($(if ($First1 -ne 0) { 1 } else { 0 }))) $Context
    Assert-CheckValue $Map "f2" ([string]$First2) $Context
    Assert-CheckValue $Map "s2" ([string]$Second2) $Context
    Assert-CheckValue $Map "n2" ([string]($(if ($Second2 -ne 0) { 1 } else { 0 }))) $Context
    Assert-CheckValue $Map "o1" ([string]$Owner1) $Context
    Assert-CheckValue $Map "o2" ([string]$Owner2) $Context
}

function Wait-Fixture([string] $Stage) {
    $Ready = $Marker + "READY role=server scenario=" + [regex]::Escape($Scenario) + " run=$RunId pid=" + $Processes.Server.Id + "\s*$"
    while ($Clock.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        foreach ($Label in $Processes.Keys) {
            $Child = $Processes[$Label]
            $UnexpectedServerExit = $Label -eq "Server" -and $Stage -eq "Listen"
            if ($Child.HasExited -and ($Child.ExitCode -ne 0 -or $UnexpectedServerExit)) {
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
    schemaVersion = 2; run = $RunId; scenario = $Scenario; status = "Failed"; error = $null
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
        $Evidence = Read-PeerEvidence $Label
        $Probe = $Evidence.owner
        if ($Probe -notin 1,2 -or $Clients.ContainsKey($Probe)) { throw "Expected distinct owners" }
        $Clients[$Probe] = $Evidence
    }
    Wait-Fixture Release
    $Server = Read-PeerEvidence Server
    if ($Server.remote.Count -eq 0) { throw "Server recorded no client receipts" }
    Assert-ScenarioEvidence $Clients $Server
    foreach ($Probe in $Clients.Keys) {
        $Evidence = $Clients[$Probe]
        foreach ($Step in $Evidence.receipt.Keys) {
            $Report.pairs += [ordered]@{
                probe = $Probe; step = $Step
                client = $Evidence.receipt[$Step]; received = $Server.remote["$Probe/$Step"]
                local = $Evidence.local["$Probe/$Step"]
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
Write-Host "Passed: $RunId ($Scenario, three peers, two replicated probes, paired scenario receipts)"
