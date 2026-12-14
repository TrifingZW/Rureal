#Requires -Version 7.0
<#
.SYNOPSIS
    Run one explicit M5-05 target through the existing evidence collectors.
.DESCRIPTION
    Pipeline: Editor + one packaged role in Development/Shipping, using fresh
    project, plugin and evidence roots. Build: just the requested target type,
    both configurations. CookPackage: one prebuilt runtime configuration.
    ColdStart: one native launch linked to a package report. No action updates
    the matrix. A cross build does not imply a native cold start.
#>
[CmdletBinding(DefaultParameterSetName = 'Pipeline', PositionalBinding = $false)]
param(
    [Parameter(Mandatory, ParameterSetName = 'Build')] [switch] $BuildOnly,
    [Parameter(Mandatory, ParameterSetName = 'Cook')] [switch] $CookPackageOnly,
    [Parameter(Mandatory, ParameterSetName = 'Startup')] [string] $PackageReport,
    [Parameter(Mandatory, ParameterSetName = 'Startup')] [string] $ProjectName,
    [Parameter(Mandatory, ParameterSetName = 'Pipeline')]
    [Parameter(Mandatory, ParameterSetName = 'Build')]
    [Parameter(Mandatory, ParameterSetName = 'Cook')] [string] $Project,
    [Parameter(Mandatory, ParameterSetName = 'Pipeline')]
    [Parameter(Mandatory, ParameterSetName = 'Build')]
    [Parameter(Mandatory, ParameterSetName = 'Cook')] [string] $EngineRoot,
    [Parameter(Mandatory)] [string] $OutputDirectory,
    [Parameter(Mandatory)] [ValidateSet('Win64', 'Mac', 'Linux', 'LinuxArm64')] [string] $Platform,
    [Parameter(Mandatory)] [ValidateSet('x86_64', 'arm64')] [string] $Architecture,
    [Parameter(Mandatory)] [ValidateSet('Editor', 'Game', 'Client', 'Server', 'UncookedOnly')] [string] $TargetType,
    [Parameter(Mandatory, ParameterSetName = 'Cook')]
    [Parameter(Mandatory, ParameterSetName = 'Startup')] [ValidateSet('Development', 'Shipping')] [string] $Configuration,
    [Parameter(ParameterSetName = 'Pipeline')]
    [Parameter(ParameterSetName = 'Build')] [string] $SourceRevision,
    [Parameter(ParameterSetName = 'Pipeline')]
    [Parameter(ParameterSetName = 'Startup')] [ValidateRange(1, 600)] [int] $TimeoutSeconds = 90,
    [Parameter(ParameterSetName = 'Pipeline')] [switch] $PackagedContentProbe,
    [Parameter(ParameterSetName = 'Pipeline')] [ValidateSet('baseline', 'rename', 'delete')] [string] $PackagedContentProbePhase,
    [string] $Module = 'rureal_template'
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')
$null = Assert-RurealReleaseTargetMatrix
$Mode = $PSCmdlet.ParameterSetName
if ($TargetType -eq 'UncookedOnly') {
    throw 'UncookedOnly is a plugin module kind, not a UE target. Use Test-RurealTargetSupport.ps1 -TargetTypes UncookedOnly.'
}
if ($TargetType -eq 'Editor' -and $Mode -ne 'Build') { throw 'Use -BuildOnly for Editor; Editor is not a packaged target.' }
if ($Mode -ne 'Startup') { $ProjectName = [IO.Path]::GetFileNameWithoutExtension($Project) }
$Config = if ($Configuration) { $Configuration } else { 'Development' }
$Spec = Get-RurealReleaseTarget $ProjectName $Platform $Architecture $TargetType $Config $Module
$Params = @{
    OutputDirectory = $OutputDirectory; Platform = $Spec.platform; Architecture = $Spec.architecture; Module = $Module
}
if ($Mode -ne 'Startup') {
    $Params.Project = $Project
    $Params.EngineRoot = $EngineRoot
}
if ($Mode -ne 'Build') { $Params.TargetType = $Spec.targetType }
if ($Configuration) { $Params.Configuration = $Spec.configuration }
if ($SourceRevision) { $Params.SourceRevision = $SourceRevision }
switch ($Mode) {
    'Build' {
        $Params.TargetTypes = @($Spec.targetType)
        $Runner = 'Invoke-Win64ReleaseEvidence.ps1'
    }
    'Cook' { $Runner = 'Invoke-Win64CookPackageEvidence.ps1' }
    'Startup' {
        $Params.PackageReport = $PackageReport
        $Params.ProjectName = $ProjectName
        $Params.TimeoutSeconds = $TimeoutSeconds
        $Runner = 'Invoke-Win64PackagedStartupEvidence.ps1'
    }
    'Pipeline' {
        $Params.TimeoutSeconds = $TimeoutSeconds
        if ($PackagedContentProbe) { $Params.PackagedContentProbe = $true }
        if ($PackagedContentProbePhase) { $Params.PackagedContentProbePhase = $PackagedContentProbePhase }
        $Runner = 'Invoke-Win64ReleasePipelineEvidence.ps1'
    }
    default { throw "Unexpected release action: $Mode" }
}
& (Join-Path $PSScriptRoot $Runner) @Params
