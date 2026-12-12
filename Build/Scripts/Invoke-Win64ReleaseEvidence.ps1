#Requires -Version 7.0
<#
.SYNOPSIS
    Collects M5-05 UBT evidence for the RurealTemplate target matrix on UE 5.8.
.DESCRIPTION
    Pass EngineRoot as the Engine directory (the one containing Build/BatchFiles)
    and OutputDirectory as a new directory outside the fixture and engine. The
    runner observes project and plugin output roots before building, then builds
    the requested target types in Development and Shipping. It reports those
    rows explicitly, marks Client/Server/Mac/Linux/Arm64 as not run unless they
    were actually built, and records clean-input provenance. It does not clean
    the project and does not collect Cook, Package, or cold-start evidence. Use a
    clean fixture checkout when the observed roots must be empty.

    Platform and architecture are target identities, not host assumptions. The
    host selects the launcher, and each passing row must have a matching deployed
    module and receipt. This does not change the historical certification matrix.
.PARAMETER ReviewDirectory
    New sibling directory of OutputDirectory for per-target M6-06 captures. The
    pipeline supplies its review directory here; standalone UBT capture is optional.
.PARAMETER Platform
    UE platform passed to UBT. Defaults to Win64.
.PARAMETER Architecture
    Target architecture passed to UBT and checked against the deployed script
    and target receipt. Defaults to x86_64.
.PARAMETER TargetTypes
    Target types to build. Defaults to Editor and Game. Client and Server are
    opt-in; the runner never turns a missing or failed build into Passed.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Project,
    [Parameter(Mandatory)] [string] $EngineRoot,
    [Parameter(Mandatory)] [string] $OutputDirectory,
    [string] $SourceRevision,
    [ValidateSet('Win64', 'Mac', 'Linux', 'LinuxArm64')] [string] $Platform = 'Win64',
    [ValidateSet('x86_64', 'arm64')] [string] $Architecture = 'x86_64',
    [ValidateNotNullOrEmpty()] [ValidateSet('Editor', 'Game', 'Client', 'Server')] [string[]] $TargetTypes = @('Editor', 'Game'),
    [ValidatePattern('\A[A-Za-z_][A-Za-z0-9_-]*\z')] [string] $Module = 'rureal_template',
    [string] $ReviewDirectory
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')

. (Join-Path $PSScriptRoot 'RurealReleaseTargetDeployment.ps1')
$ReleaseHost = Get-RurealReleaseHost
if (@($TargetTypes | Sort-Object -Unique).Count -ne $TargetTypes.Count) { throw 'Duplicate target type.' }

function Get-BuildRootState([string] $Name, [string] $Path) {
    $State = [ordered] @{
        name = $Name
        path = $Path
        exists = $false
        entryCount = 0
        clean = $true
        error = $null
    }
    try {
        if (-not (Test-Path -LiteralPath $Path)) {
            return $State
        }
        $Item = Get-Item -LiteralPath $Path -Force
        $State.exists = $true
        if ($Item -isnot [IO.DirectoryInfo] -or ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            $State.entryCount = 1
            $State.clean = $false
            $State.error = 'Expected a directory.'
            return $State
        }
        # Count top-level entries only; never recurse into generated trees.
        $State.entryCount = @(Get-ChildItem -LiteralPath $Path -Force).Count
        $State.clean = $State.entryCount -eq 0
    } catch {
        $State.clean = $false
        $State.error = $_.Exception.Message
    }
    return $State
}

$Project = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Project)
$EngineRoot = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($EngineRoot)
$OutputDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
# A new directory keeps failed or blocked rows from inheriting logs from an earlier run.
if (Test-Path -LiteralPath $OutputDirectory) { throw "OutputDirectory already exists: $OutputDirectory" }
if ($ReviewDirectory) {
    $ReviewDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ReviewDirectory)
    if ((Split-Path -Parent $ReviewDirectory) -cne (Split-Path -Parent $OutputDirectory) -or
        $ReviewDirectory -eq $OutputDirectory -or (Test-Path -LiteralPath $ReviewDirectory)) {
        throw 'ReviewDirectory must be a new sibling of OutputDirectory.'
    }
}
$null = New-Item -ItemType Directory -Path $OutputDirectory
if ($ReviewDirectory) { $null = New-Item -ItemType Directory -Path $ReviewDirectory }

# Clean-input provenance is observed before any build and only at these roots.
$ProjectDirectory = Split-Path -Parent $Project
$ProjectName = [IO.Path]::GetFileNameWithoutExtension($Project)
$PluginRoot = Join-Path $ProjectDirectory 'Plugins/Rureal'
$BuildRoots = @()
foreach ($Relative in @('Intermediate', 'Binaries')) {
    $BuildRoots += Get-BuildRootState "project.$Relative" (Join-Path $ProjectDirectory $Relative)
}
if ($PluginRoot -and (Test-Path -LiteralPath (Join-Path $PluginRoot 'Rureal.uplugin') -PathType Leaf)) {
    foreach ($Relative in @('Intermediate', 'Binaries')) {
        $BuildRoots += Get-BuildRootState "plugin.$Relative" (Join-Path $PluginRoot $Relative)
    }
}
$ObservedInputsClean = @($BuildRoots).Count -eq 4 -and @($BuildRoots | Where-Object { -not $_.clean }).Count -eq 0
$ObservedAt = [DateTime]::UtcNow.ToString('o')

$Build = Join-Path $EngineRoot $ReleaseHost.build
$VersionPath = Join-Path $EngineRoot 'Build/Build.version'
$EngineVersion = $null
$BlockedReason = $null
try {
    if ($ReleaseHost.platform -eq 'Unknown') { throw 'Unsupported build host.' }
    if ($IsWindows -and ($Project -match '[%!"^&|<>\r\n]' -or $EngineRoot -match '[%!"^&|<>\r\n]')) {
        throw 'Unsupported character in a Build.bat path.'
    }
    foreach ($Relative in @('Rust/Cargo.toml', 'Plugins/Rureal/Rureal.uplugin', 'Plugins/Rureal/Rust/Cargo.toml')) {
        if (-not (Test-Path -LiteralPath (Join-Path $ProjectDirectory $Relative) -PathType Leaf)) {
            throw "Required deployment input missing: $Relative"
        }
    }
    if ([IO.Path]::GetExtension($Project) -cne '.uproject' -or -not (Test-Path -LiteralPath $Project -PathType Leaf)) {
        throw "Project file not found: $Project"
    }
    if (-not (Test-Path -LiteralPath $Build -PathType Leaf)) {
        throw "UBT launcher not found: $Build"
    }
    if ([string]::IsNullOrWhiteSpace($ProjectName)) {
        throw "Could not derive a target name from: $Project"
    }
    $EngineVersion = Get-Content -LiteralPath $VersionPath -Raw | ConvertFrom-Json
    if ($EngineVersion.MajorVersion -ne 5 -or $EngineVersion.MinorVersion -ne 8) {
        throw "Expected UE 5.8; see $VersionPath."
    }
} catch {
    $BlockedReason = $_.Exception.Message
}

$Results = foreach ($TargetType in $TargetTypes) {
    foreach ($Configuration in @('Development', 'Shipping')) {
        $Spec = Get-RurealReleaseTarget $ProjectName $Platform $Architecture $TargetType $Configuration $Module
        $Target = $Spec.target
        $LogName = "$Platform-$Target-$Configuration.log"
        $BuildArguments = @($Target, $Spec.platform, $Configuration, "-Architecture=$($Spec.ueArchitecture)", "-Project=$Project", '-WaitMutex')
        $Result = [ordered] @{
            target = $Target
            targetType = $Spec.targetType
            platform = $Spec.platform
            architecture = $Spec.architecture
            targetTriple = $Spec.targetTriple
            deployment = $null
            configuration = $Configuration
            buildArguments = $BuildArguments
            buildStatus = 'Blocked'
            exitCode = $null
            reason = $BlockedReason
            buildLog = $null
            buildLogSha256 = $null
            cookPackage = 'NotRun'
            coldStart = 'NotRun'
        }

        if ($TargetType -eq 'Editor' -and $Configuration -eq 'Shipping') {
            $Result.buildStatus = 'Unsupported'
            $Result.reason = 'Unreal Engine does not support the Editor Shipping configuration.'
            $Result
            continue
        }

        $Definition = Join-Path $ProjectDirectory "Source/$Target.Target.cs"
        if (-not $BlockedReason -and (-not (Test-Path -LiteralPath $Definition -PathType Leaf) -or
            (Get-RurealTargetDefinition (Get-Item -LiteralPath $Definition)).targetType -cne $Spec.targetType)) {
            $Result.reason = "Missing or incorrect TargetType.$TargetType definition: $Definition"
        } elseif (-not $BlockedReason) {
            Write-Host "Building $Target $Platform $Architecture $Configuration"
            $LogPath = Join-Path $OutputDirectory $LogName
            try {
                $PreviousPackage = $env:RUREAL_STAGE_PACKAGE
                try {
                    $env:RUREAL_STAGE_PACKAGE = $Module
                    & $Build @BuildArguments 2>&1 | Tee-Object -FilePath $LogPath | Out-Host
                    $Result.exitCode = $LASTEXITCODE
                } finally {
                    $env:RUREAL_STAGE_PACKAGE = $PreviousPackage
                }
                if ($Result.exitCode -eq 0) {
                    $Result.deployment = Get-RurealReleaseDeployment $ProjectDirectory $Spec
                    if ($ReviewDirectory) {
                        $Result.deployment.capture = Save-RurealReleaseTargetCapture $ProjectDirectory $ReviewDirectory $Spec $Result.deployment
                    }
                    $Result.buildStatus = 'Passed'
                } else {
                    $Result.buildStatus = 'Failed'
                    $Result.reason = "$Build exited with code $($Result.exitCode)."
                }
            } catch {
                $Result.buildStatus = 'Failed'
                $Result.reason = $_.Exception.Message
            }
            if (Test-Path -LiteralPath $LogPath -PathType Leaf) {
                $Result.buildLog = $LogName
                try {
                    $Result.buildLogSha256 = Get-RurealReleaseDigest $LogPath
                } catch {
                    $Result.buildStatus = 'Failed'
                    $Result.reason = $_.Exception.Message
                }
            } elseif ($Result.buildStatus -eq 'Passed') {
                $Result.buildStatus = 'Failed'
                $Result.reason = 'UBT reported success, but no build log was captured.'
            }
        }
        $Result
    }
}

$AllPassed = @($Results | Where-Object buildStatus -EQ 'Passed').Count -gt 0 -and
    @($Results | Where-Object { $_.buildStatus -notin @('Passed', 'Unsupported') }).Count -eq 0
$CleanBuildVerified = $ObservedInputsClean -and -not $BlockedReason -and $AllPassed
$Matrix = @(
    foreach ($Entry in $Results) {
        [ordered] @{
            targetType = $Entry.targetType
            platform = $Entry.platform
            architecture = $Entry.architecture
            targetTriple = $Entry.targetTriple
            configuration = $Entry.configuration
            target = $Entry.target
            status = $Entry.buildStatus
            reason = $Entry.reason
            evidence = $Entry.buildLog
            buildArguments = @($Entry.buildArguments)
            exitCode = $Entry.exitCode
            buildLogSha256 = $Entry.buildLogSha256
            sourceRevision = $SourceRevision
        }
    }
)

# The declaration stays the certification source of truth. This run can add
# evidence for a row, but it must not relabel an unexecuted row as Passed.
$Declaration = @(Get-RurealReleaseTargetMatrix)
$ExecutedKeys = @($Results | ForEach-Object {
    "$($_.platform)|$($_.architecture)|$($_.targetType)|$($_.configuration)"
})
$OutsideMatrix = @(
    foreach ($Row in $Declaration) {
        if ($ExecutedKeys -contains $Row.key) {
            continue
        }
        $Scope = if ($Row.dimension -eq 'TargetType') { $Row.targetType }
            elseif ($Row.dimension -eq 'Architecture') { 'Arm64' }
            else { $Row.platform }
        [ordered] @{
            scope = $Scope
            dimension = $Row.dimension
            platform = $Row.platform
            architecture = $Row.architecture
            targetType = $Row.targetType
            configuration = $Row.configuration
            declaredStatus = $Row.status
            status = if ($Row.status -eq 'Unsupported') { 'Unsupported' } else { 'NotRun' }
            reason = if ($Row.status -eq 'Unsupported') { $Row.reason } else { 'Not requested in this build run.' }
            evidence = $null
        }
    }
)

$Report = [ordered] @{
    project = $Project
    projectName = $ProjectName
    pluginRoot = $PluginRoot
    engineRoot = $EngineRoot
    buildLauncher = $Build
    engineVersion = $EngineVersion
    platform = $Platform
    architecture = $Architecture
    targetTypes = @($TargetTypes)
    module = $Module
    reviewDirectory = $ReviewDirectory
    host = $ReleaseHost
    sourceRevision = $SourceRevision
    cleanBuild = [ordered] @{
        inputsClean = $ObservedInputsClean
        verified = $CleanBuildVerified
        observedAtUtc = $ObservedAt
        roots = @($BuildRoots)
        note = 'Observes project and plugin Intermediate/Binaries state before building, top level only. The runner does not clean, and this does not cover Engine, DDC, Cook, Package, or runtime evidence.'
    }
    cleanBuildVerified = $CleanBuildVerified
    matrix = @($Matrix)
    targets = @($Results)
    targetMatrix = @($Declaration)
    outsideMatrix = @($OutsideMatrix)
}
$ReportPath = Join-Path $OutputDirectory 'release-evidence.json'
$Report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ReportPath -Encoding utf8
Write-Host "Release evidence: $ReportPath"

$Incomplete = @($Results | Where-Object { $_.buildStatus -notin @('Passed', 'Unsupported') })
if ($Incomplete.Count -gt 0) {
    throw "$($Incomplete.Count) target build(s) failed or were blocked; see $ReportPath."
}
