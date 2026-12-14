#Requires -Version 7.0
<#
.SYNOPSIS
    Run one isolated three-process Win64 replication scenario.
.DESCRIPTION
    Compatibility entry for the plugin-root path referenced by the roadmap.
    Forwards every parameter to Scripts/Invoke-Win64ReplicationFixture.ps1,
    which owns staging, process control and evidence collection.

    The scenario is mandatory and is forwarded as -RurealNetworkScenario.
    Each run produces one scenario's receipts; a single process run never
    claims evidence for another scenario.
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory)] [string] $EditorExecutable,
    [Parameter(Mandatory)] [string] $FixtureDll,
    [Parameter(Mandatory)]
    [ValidateSet("Delivery", "Validation", "Conditions", "Loss", "Disconnect", "ComponentSubobjects", "DeclaredRpc")]
    [string] $Scenario,
    [string] $PluginDirectory = (Join-Path $PSScriptRoot ".."),
    [ValidateRange(1024, 65535)] [int] $Port = 17777,
    [ValidateRange(10, 3600)] [int] $TimeoutSeconds = 360
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

& (Join-Path $PSScriptRoot "Scripts/Invoke-Win64ReplicationFixture.ps1") @PSBoundParameters
