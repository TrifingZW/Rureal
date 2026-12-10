#Requires -Version 7.0
<#
.SYNOPSIS
    Orchestrates M5-05 clean-input UBT, Game Cook/Package and cold-start evidence
    for Win64 RurealTemplate on UE 5.8.
.DESCRIPTION
    Composes the existing Win64 release, Cook/Package and packaged-startup
    runners. The pipeline runs one UBT Editor/Game Development/Shipping matrix,
    then cooks, packages and starts the Win64 Game for Development and Shipping.
    It never deletes project, plugin, engine or evidence files. It refuses to run
    downstream rows unless the observed project/plugin Intermediate and Binaries
    roots were clean and the matching Game build row passed. Every expected row is
    written to release-pipeline-evidence.json, including Blocked rows that were
    not run. Each row records explicit provenance, and child evidence that does
    not agree with the expected identity, report digest, or prerequisite row is
    composed as Failed instead of Passed.

    The packaged content probe is opt-in. Supply both -PackagedContentProbe and
    -PackagedContentProbePhase to generate a fresh run ID per Game configuration
    and require the matching PASS receipt before a cold-start row can pass.

    Platform and architecture are explicit target identities. The default is the
    certified Win64/x86_64 matrix. The composed Cook/Package and cold-start child
    runners only support Win64/x86_64, so any other identity is reported as
    Unsupported for those steps rather than being guessed or silently passed.
.PARAMETER Platform
    UE platform used for the build matrix and manifest identity checks. Defaults
    to Win64.
.PARAMETER Architecture
    UE architecture used for the build matrix and manifest identity checks.
    Defaults to x86_64.
.PARAMETER PackagedContentProbe
    Request the packaged content probe in both Game startup rows. The pipeline
    generates a new nonzero 32-digit run ID for each configuration and records
    it in the aggregate report and the row provenance.
.PARAMETER PackagedContentProbePhase
    Required with -PackagedContentProbe. Selects the capture phase whose PASS
    receipt the packaged probe must write.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Project,
    [Parameter(Mandatory)] [string] $EngineRoot,
    [Parameter(Mandatory)] [string] $OutputDirectory,
    [string] $SourceRevision,
    [string] $Platform = 'Win64',
    [string] $Architecture = 'x86_64',
    [switch] $PackagedContentProbe,
    [ValidateSet('baseline', 'rename', 'delete')] [string] $PackagedContentProbePhase
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')

$Module = 'rureal_template'

function Resolve-FileSystemPath([string] $Path) {
    $Provider = $null
    $Drive = $null
    $Resolved = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath(
        $Path, [ref] $Provider, [ref] $Drive)
    if ($Provider.Name -ne 'FileSystem') {
        throw "Expected a filesystem path: $Path"
    }
    return [IO.Path]::TrimEndingDirectorySeparator($Resolved)
}

function Assert-NoReparseAncestor([string] $Path) {
    for ($Directory = [IO.DirectoryInfo]::new($Path); $null -ne $Directory; $Directory = $Directory.Parent) {
        if ($Directory.Exists -and ($Directory.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Reparse points are not supported in evidence or output paths: $($Directory.FullName)"
        }
    }
}

function Test-PathOverlap([string] $First, [string] $Second) {
    $A = [IO.Path]::TrimEndingDirectorySeparator($First)
    $B = [IO.Path]::TrimEndingDirectorySeparator($Second)
    if ($A.Equals($B, [StringComparison]::OrdinalIgnoreCase)) {
        return $true
    }
    $ASeparator = $A + [IO.Path]::DirectorySeparatorChar
    $BSeparator = $B + [IO.Path]::DirectorySeparatorChar
    return $A.StartsWith($BSeparator, [StringComparison]::OrdinalIgnoreCase) -or
        $B.StartsWith($ASeparator, [StringComparison]::OrdinalIgnoreCase)
}

function Test-SamePath([string] $First, [string] $Second) {
    if ([string]::IsNullOrWhiteSpace($First) -or [string]::IsNullOrWhiteSpace($Second)) {
        return $false
    }
    try {
        $A = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($First))
        $B = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($Second))
        return $A.Equals($B, [StringComparison]::OrdinalIgnoreCase)
    } catch {
        return $false
    }
}

function Test-Sha256Hex([string] $Value) {
    if ([string]::IsNullOrWhiteSpace($Value)) {
        return $false
    }
    return $Value -cmatch '\A[0-9a-f]{64}\z'
}

function Get-FileSha256([string] $Path) {
    if ([string]::IsNullOrWhiteSpace($Path) -or
        -not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return $null
    }
    try {
        $Stream = [IO.File]::OpenRead($Path)
        try {
            $Sha = [Security.Cryptography.SHA256]::Create()
            try {
                $Digest = $Sha.ComputeHash($Stream)
            } finally {
                $Sha.Dispose()
            }
        } finally {
            $Stream.Dispose()
        }
        return [BitConverter]::ToString($Digest).Replace('-', '').ToLowerInvariant()
    } catch {
        return $null
    }
}

function Read-ChildReport([string] $Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return $null
    }
    $Bytes = [IO.File]::ReadAllBytes($Path)
    $Text = [Text.Encoding]::UTF8.GetString($Bytes).TrimStart([char] 0xFEFF)
    $Data = $Text | ConvertFrom-Json -AsHashtable
    if ($Data -isnot [System.Collections.IDictionary]) {
        throw "Expected a JSON object in $Path."
    }
    $Sha = [Security.Cryptography.SHA256]::Create()
    try {
        $Digest = $Sha.ComputeHash($Bytes)
    } finally {
        $Sha.Dispose()
    }
    return [pscustomobject] @{
        Data = $Data
        Sha256 = [BitConverter]::ToString($Digest).Replace('-', '').ToLowerInvariant()
    }
}

function Get-EvidenceFileRelative([string] $Base, [string] $Path) {
    if ([string]::IsNullOrWhiteSpace($Path) -or
        -not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return $null
    }
    return [IO.Path]::GetRelativePath($Base, $Path).Replace('\', '/')
}

function Get-IdentityProblems($Identity, [string] $Configuration, [string] $Target, [string] $Platform, [string] $Architecture) {
    if ($Identity -isnot [System.Collections.IDictionary]) {
        return @('manifestIdentity is missing or is not an object.')
    }
    $Problems = @()
    if ([string] $Identity.module -cne $Module) {
        $Problems += "manifestIdentity.module is not '$Module'."
    }
    if ([string] $Identity.targetName -cne $Target) {
        $Problems += "manifestIdentity.targetName is not '$Target'."
    }
    if ([string] $Identity.targetType -cne 'Game') {
        $Problems += 'manifestIdentity.targetType is not Game.'
    }
    if ([string] $Identity.platform -cne $Platform) {
        $Problems += "manifestIdentity.platform is not '$Platform'."
    }
    if ([string] $Identity.arch -cne $Architecture) {
        $Problems += "manifestIdentity.arch is not '$Architecture'."
    }
    if ([string] $Identity.configuration -cne $Configuration) {
        $Problems += "manifestIdentity.configuration is not '$Configuration'."
    }
    $ExpectedProfile = if ($Configuration -eq 'Shipping') { 'release' } else { 'debug' }
    if ([string] $Identity.profile -cne $ExpectedProfile) {
        $Problems += "manifestIdentity.profile is not '$ExpectedProfile'."
    }
    return $Problems
}

function Invoke-ChildRunner {
    param(
        [Parameter(Mandatory)] [string] $ScriptPath,
        [Parameter(Mandatory)] [hashtable] $Arguments,
        [Parameter(Mandatory)] [string] $LogPath
    )
    $Failure = $null
    try {
        Set-Content -LiteralPath $LogPath -Value "Orchestrator: $ScriptPath" -Encoding utf8
    } catch {
        # Log capture is secondary; the child report remains authoritative.
    }
    try {
        & $ScriptPath @Arguments 6>&1 2>&1 | Tee-Object -FilePath $LogPath -Append | Out-Host
    } catch {
        $Failure = $_.Exception.Message
        try {
            Add-Content -LiteralPath $LogPath -Value "Orchestrator: $Failure" -Encoding utf8
        } catch {
            # Keep the original child failure; log capture is secondary.
        }
    }
    return [pscustomobject] @{
        Failed = [bool] $Failure
        Error = $Failure
    }
}

if ($PackagedContentProbe -and [string]::IsNullOrWhiteSpace($PackagedContentProbePhase)) {
    throw '-PackagedContentProbe requires -PackagedContentProbePhase.'
}
if (-not $PackagedContentProbe -and -not [string]::IsNullOrWhiteSpace($PackagedContentProbePhase)) {
    throw '-PackagedContentProbePhase requires -PackagedContentProbe.'
}

$Project = Resolve-FileSystemPath $Project
$EngineRoot = Resolve-FileSystemPath $EngineRoot
$OutputDirectory = Resolve-FileSystemPath $OutputDirectory
$ProjectDirectory = Split-Path -Parent $Project
$ProjectName = [IO.Path]::GetFileNameWithoutExtension($Project)
$PluginRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

if (Test-PathOverlap $OutputDirectory $ProjectDirectory) {
    throw "OutputDirectory must be outside the project directory: $OutputDirectory"
}
if (Test-PathOverlap $OutputDirectory $EngineRoot) {
    throw "OutputDirectory must be outside the engine directory: $OutputDirectory"
}
if ($PluginRoot -and (Test-PathOverlap $OutputDirectory $PluginRoot)) {
    throw "OutputDirectory must be outside the plugin directory: $OutputDirectory"
}
Assert-NoReparseAncestor $OutputDirectory
if (Test-Path -LiteralPath $OutputDirectory) {
    throw "OutputDirectory already exists: $OutputDirectory"
}
$null = New-Item -ItemType Directory -Path $OutputDirectory
$LogsDirectory = Join-Path $OutputDirectory 'logs'
$null = New-Item -ItemType Directory -Path $LogsDirectory
$null = New-Item -ItemType Directory -Path (Join-Path $OutputDirectory 'cook-package')
$null = New-Item -ItemType Directory -Path (Join-Path $OutputDirectory 'startup')

$BuildRunner = Join-Path $PSScriptRoot 'Invoke-Win64ReleaseEvidence.ps1'
$CookRunner = Join-Path $PSScriptRoot 'Invoke-Win64CookPackageEvidence.ps1'
$StartupRunner = Join-Path $PSScriptRoot 'Invoke-Win64PackagedStartupEvidence.ps1'

$BuildOutput = Join-Path $OutputDirectory 'build'
$BuildReportPath = Join-Path $BuildOutput 'release-evidence.json'
$BuildLog = Join-Path $LogsDirectory 'build.log'

$BuildArguments = @{
    Project = $Project
    EngineRoot = $EngineRoot
    OutputDirectory = $BuildOutput
    Platform = $Platform
    Architecture = $Architecture
}
if (-not [string]::IsNullOrWhiteSpace($SourceRevision)) {
    $BuildArguments.SourceRevision = $SourceRevision
}

$BuildRecord = $null
$BuildReport = $null
$BuildReportSha256 = $null
$BuildError = $null
$BuildResult = Invoke-ChildRunner -ScriptPath $BuildRunner -Arguments $BuildArguments -LogPath $BuildLog
try {
    $BuildRecord = Read-ChildReport $BuildReportPath
    if ($BuildRecord) {
        $BuildReport = $BuildRecord.Data
        $BuildReportSha256 = $BuildRecord.Sha256
    }
} catch {
    $BuildError = "Could not read build evidence: $($_.Exception.Message)"
}
$BuildReportRelative = Get-EvidenceFileRelative $OutputDirectory $BuildReportPath

$BuildProblems = [Collections.Generic.List[string]]::new()
$BuildRows = @()
$MatrixRows = @()
$TargetRows = @()
$CleanInputs = $false
$CleanVerified = $false
$CleanObservedAtUtc = $null
$BuildSourceRevision = $SourceRevision

if ($BuildReport) {
    $BuildSourceRevision = $BuildReport.sourceRevision
    if (-not (Test-SamePath ([string] $BuildReport.project) $Project)) {
        $BuildProblems.Add('release-evidence.json does not identify the requested project.')
    }
    if (-not (Test-SamePath ([string] $BuildReport.engineRoot) $EngineRoot)) {
        $BuildProblems.Add('release-evidence.json does not identify the requested engine root.')
    }
    if ([string] $BuildReport.projectName -cne $ProjectName) {
        $BuildProblems.Add("release-evidence.json projectName is not '$ProjectName'.")
    }
    if ([string] $BuildReport.platform -cne $Platform) {
        $BuildProblems.Add("release-evidence.json platform is not '$Platform'.")
    }
    if ([string] $BuildReport.architecture -cne $Architecture) {
        $BuildProblems.Add("release-evidence.json architecture is not '$Architecture'.")
    }
    $ReportedRevision = if ($null -eq $BuildReport.sourceRevision) { '' } else { [string] $BuildReport.sourceRevision }
    $RequestedRevision = if ($null -eq $SourceRevision) { '' } else { [string] $SourceRevision }
    if ($ReportedRevision -cne $RequestedRevision) {
        $BuildProblems.Add('release-evidence.json sourceRevision does not match the pipeline input.')
    }
    if ($BuildReport.cleanBuild -isnot [System.Collections.IDictionary]) {
        $BuildProblems.Add('release-evidence.json cleanBuild is missing or is not an object.')
    } else {
        $Clean = $BuildReport.cleanBuild
        if ($Clean.inputsClean -isnot [bool]) {
            $BuildProblems.Add('cleanBuild.inputsClean is missing or is not a boolean.')
        } else {
            $CleanInputs = [bool] $Clean.inputsClean
        }
        if ($Clean.verified -isnot [bool]) {
            $BuildProblems.Add('cleanBuild.verified is missing or is not a boolean.')
        } else {
            $CleanVerified = [bool] $Clean.verified
        }
        if ([string]::IsNullOrWhiteSpace([string] $Clean.observedAtUtc)) {
            $BuildProblems.Add('cleanBuild.observedAtUtc is missing.')
        } else {
            $CleanObservedAtUtc = [string] $Clean.observedAtUtc
        }
        if ($CleanVerified -and -not $CleanInputs) {
            $BuildProblems.Add('cleanBuild.verified is true while cleanBuild.inputsClean is false.')
        }
    }
    if ($null -ne $BuildReport.matrix) {
        $MatrixRows = @($BuildReport.matrix)
    }
    if ($null -ne $BuildReport.targets) {
        $TargetRows = @($BuildReport.targets)
    }
}

$ExpectedBuildRows = @(
    [ordered] @{ targetType = 'Editor'; configuration = 'Development'; target = "${ProjectName}Editor" }
    [ordered] @{ targetType = 'Editor'; configuration = 'Shipping'; target = "${ProjectName}Editor" }
    [ordered] @{ targetType = 'Game'; configuration = 'Development'; target = $ProjectName }
    [ordered] @{ targetType = 'Game'; configuration = 'Shipping'; target = $ProjectName }
)

if ($BuildReport -and $MatrixRows.Count -ne $ExpectedBuildRows.Count) {
    $BuildProblems.Add("release-evidence.json has $($MatrixRows.Count) matrix rows; expected $($ExpectedBuildRows.Count).")
}

$MatchedMatrixKeys = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach ($Expected in $ExpectedBuildRows) {
    $RowProblems = @()
    $Match = $null
    if ($MatrixRows.Count -gt 0) {
        $RowMatches = @($MatrixRows | Where-Object {
            $_ -is [System.Collections.IDictionary] -and
            [string] $_['platform'] -eq $Platform -and
            ([string]::IsNullOrEmpty([string] $_['architecture']) -or [string] $_['architecture'] -eq $Architecture) -and
            [string] $_['targetType'] -eq $Expected.targetType -and
            [string] $_['configuration'] -eq $Expected.configuration -and
            [string] $_['target'] -eq $Expected.target
        })
        if ($RowMatches.Count -eq 1) {
            $Match = $RowMatches[0]
            $null = $MatchedMatrixKeys.Add("$($Expected.targetType)|$($Expected.configuration)|$($Expected.target)")
        } elseif ($RowMatches.Count -gt 1) {
            $RowProblems += 'Expected exactly one matching matrix row, found duplicates.'
        }
    }
    if (-not $BuildReport) {
        $RowProblems += 'Build evidence is unavailable.'
    } elseif (-not $Match) {
        $RowProblems += 'Expected row is missing from release-evidence.json.'
    }

    $ReportedStatus = if ($Match) { [string] $Match.status } else { $null }
    $RowStatus = $ReportedStatus
    if ($RowStatus -notin @('Passed', 'Failed', 'Blocked', 'NotRun', 'Unsupported')) {
        $RowProblems += "Matrix status '$RowStatus' is not Passed, Failed, Blocked, NotRun or Unsupported."
        $RowStatus = 'Failed'
    }

    $EvidencePath = $null
    $LogSha256 = $null
    $TargetRow = $null
    if ($Match) {
        $EvidenceName = [string] $Match.evidence
        if (-not [string]::IsNullOrWhiteSpace($EvidenceName)) {
            $EvidencePath = Get-EvidenceFileRelative $OutputDirectory (Join-Path $BuildOutput $EvidenceName)
            if ($EvidencePath) {
                $LogSha256 = Get-FileSha256 (Join-Path $OutputDirectory $EvidencePath)
            }
        }
        if ($TargetRows.Count -gt 0) {
            $TargetMatches = @($TargetRows | Where-Object {
                $_ -is [System.Collections.IDictionary] -and
                [string] $_['platform'] -eq $Platform -and
                ([string]::IsNullOrEmpty([string] $_['architecture']) -or [string] $_['architecture'] -eq $Architecture) -and
                [string] $_['targetType'] -eq $Expected.targetType -and
                [string] $_['configuration'] -eq $Expected.configuration -and
                [string] $_['target'] -eq $Expected.target
            })
            if ($TargetMatches.Count -eq 1) {
                $TargetRow = $TargetMatches[0]
            } elseif ($TargetMatches.Count -gt 1) {
                $RowProblems += 'Expected exactly one matching targets row, found duplicates.'
            }
        }
        if (-not $TargetRow) {
            $RowProblems += 'Expected provenance row is missing from release-evidence.json targets.'
        }
    }

    if ($RowStatus -eq 'Passed') {
        if (-not $EvidencePath) {
            $RowProblems += 'Passed row has no captured build log.'
        } elseif (-not (Test-Sha256Hex $LogSha256)) {
            $RowProblems += 'Passed row build log could not be hashed.'
        }
    }
    if ($TargetRow) {
        if ([string] $TargetRow.buildLog -cne [string] $Match.evidence) {
            $RowProblems += 'Matrix evidence name does not match the targets row buildLog.'
        }
        if ($RowStatus -eq 'Passed') {
            if ([string] $TargetRow.buildStatus -cne 'Passed') {
                $RowProblems += 'Targets row buildStatus does not agree with the matrix status.'
            }
            if ($null -eq $TargetRow.exitCode -or [int] $TargetRow.exitCode -ne 0) {
                $RowProblems += 'Passed row does not record a zero build exit code.'
            }
            if (-not (Test-Sha256Hex ([string] $TargetRow.buildLogSha256))) {
                $RowProblems += 'Passed row does not record a valid build log SHA-256.'
            } elseif ([string] $TargetRow.buildLogSha256 -cne $LogSha256) {
                $RowProblems += 'Build log SHA-256 does not match the targets row.'
            }
        }
    }

    if ($RowProblems.Count -gt 0) {
        $RowStatus = 'Failed'
        foreach ($Problem in $RowProblems) {
            $BuildProblems.Add("$($Expected.target) $Platform $($Expected.configuration): $Problem")
        }
    }

    $BuildRows += [ordered] @{
        targetType = $Expected.targetType
        platform = $Platform
        architecture = $Architecture
        configuration = $Expected.configuration
        target = $Expected.target
        status = $RowStatus
        reason = if ($Match -and $RowProblems.Count -eq 0) { $Match.reason } else { $RowProblems -join ' ' }
        evidence = $EvidencePath
        provenance = [ordered] @{
            kind = 'ubtBuild'
            report = $BuildReportRelative
            reportSha256 = $BuildReportSha256
            sourceRevision = $BuildSourceRevision
            engineVersion = if ($BuildReport) { $BuildReport.engineVersion } else { $null }
            buildLauncher = if ($BuildReport) { $BuildReport.buildLauncher } else { $null }
            cleanBuild = [ordered] @{
                inputsClean = $CleanInputs
                verified = $CleanVerified
                observedAtUtc = $CleanObservedAtUtc
            }
            buildArguments = if ($TargetRow) { @($TargetRow.buildArguments) } else { @() }
            exitCode = if ($TargetRow) { $TargetRow.exitCode } else { $null }
            log = $EvidencePath
            logSha256 = $LogSha256
            verification = [ordered] @{
                verified = $RowProblems.Count -eq 0
                problems = @($RowProblems)
            }
        }
    }
}

if ($BuildReport) {
    $UnmatchedRows = @($MatrixRows | Where-Object {
        if ($_ -isnot [System.Collections.IDictionary]) { return $true }
        $Key = "$([string] $_['targetType'])|$([string] $_['configuration'])|$([string] $_['target'])"
        return -not $MatchedMatrixKeys.Contains($Key)
    })
    if ($UnmatchedRows.Count -gt 0) {
        $BuildProblems.Add("release-evidence.json contains $($UnmatchedRows.Count) matrix row(s) outside the $Platform $Architecture Editor/Game Development/Shipping matrix.")
    }
    $NonPassedBuildRows = @($BuildRows | Where-Object { $_.status -notin @('Passed', 'NotRun', 'Unsupported') })
    if ($CleanVerified -and $NonPassedBuildRows.Count -gt 0) {
        $BuildProblems.Add('cleanBuild.verified is true while at least one build row is not Passed.')
    }
    if ($BuildResult.Failed -and $NonPassedBuildRows.Count -eq 0) {
        $BuildProblems.Add('The build child runner reported failure while its evidence says every row passed.')
    }
    if (-not $CleanVerified -and $CleanInputs -and $NonPassedBuildRows.Count -eq 0) {
        $BuildProblems.Add('cleanBuild.verified is false although the inputs were clean and every row passed.')
    }
}

$BuildStatus = 'Failed'
$BuildReason = $null
if (-not $BuildReport) {
    $BuildReason = @($BuildResult.Error, $BuildError, 'release-evidence.json was not written.') |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) } |
        Select-Object -First 1
} elseif ($BuildProblems.Count -gt 0) {
    $BuildStatus = 'Failed'
    $BuildReason = "Build evidence failed provenance validation: $($BuildProblems -join ' ')"
} else {
    $BuildStatuses = @($BuildRows | ForEach-Object { $_.status })
    if ($BuildStatuses -contains 'Failed') {
        $BuildStatus = 'Failed'
        $BuildReason = 'At least one UBT matrix row failed.'
    } elseif ($BuildStatuses -contains 'Blocked') {
        $BuildStatus = 'Blocked'
        $BuildReason = 'At least one UBT matrix row was blocked.'
    } elseif ($BuildRows.Count -ne $ExpectedBuildRows.Count) {
        $BuildStatus = 'Failed'
        $BuildReason = 'The build report does not contain the complete expected matrix.'
    } elseif (-not $CleanVerified) {
        $BuildStatus = 'Blocked'
        $BuildReason = 'cleanBuild.verified is false; the observed inputs were not clean or the matrix did not complete.'
    } else {
        $BuildStatus = 'Passed'
    }
}

$ReportedCleanVerified = $CleanVerified
# Do not keep a verified flag from evidence that failed the pipeline's own
# provenance checks or whose composed build status is not Passed.
$CleanVerified = $CleanVerified -and $BuildStatus -eq 'Passed'

$CleanBuild = [ordered] @{
    status = $BuildStatus
    reason = $BuildReason
    inputsClean = $CleanInputs
    verified = $CleanVerified
    reportedVerified = $ReportedCleanVerified
    observedAtUtc = $CleanObservedAtUtc
    report = $BuildReportRelative
    reportSha256 = $BuildReportSha256
    roots = if ($BuildReport -and $BuildReport.cleanBuild -is [System.Collections.IDictionary]) { @($BuildReport.cleanBuild.roots) } else { @() }
    provenanceProblems = $BuildProblems.ToArray()
}

$ProbeRequested = [bool] $PackagedContentProbe
$ProbeRunIds = [ordered] @{}
$Rows = @()
foreach ($Configuration in @('Development', 'Shipping')) {
    $ProbeRunIds[$Configuration] = $null
    $GameRow = @($BuildRows |
        Where-Object { $_.targetType -eq 'Game' -and $_.configuration -eq $Configuration }) |
        Select-Object -First 1
    $GameStatus = if ($GameRow) { [string] $GameRow.status } else { $null }
    $GameProvenance = if ($GameRow) { $GameRow.provenance } else { $null }

    $CookOutput = Join-Path (Join-Path $OutputDirectory 'cook-package') $Configuration
    $CookReportPath = Join-Path $CookOutput 'cook-package-evidence.json'
    $CookLog = Join-Path $LogsDirectory "cook-package-$Configuration.log"
    $CookRecord = $null
    $CookReport = $null
    $CookReportSha256 = $null
    $CookStatus = 'Blocked'
    $CookReason = $null
    $CookError = $null
    $CookReportedStatus = $null
    $CookProblems = @()
    # The composed Cook/Package and cold-start runners read a Win64/x86_64
    # archive layout. Other identities are declared Unsupported, not attempted.
    $CookSupported = $Platform -eq 'Win64' -and $Architecture -eq 'x86_64'

    if (-not $CookSupported) {
        $CookStatus = 'Unsupported'
        $CookReason = "Cook/Package and cold-start runners only support Win64/x86_64; $Platform/$Architecture is not implemented."
    } elseif (-not $BuildReport) {
        $CookReason = "Build evidence is unavailable: $BuildReason"
    } elseif (-not $CleanInputs) {
        $CookReason = 'The observed project/plugin Intermediate and Binaries roots were not clean; Cook/Package was not run.'
    } elseif (-not $GameRow) {
        $CookReason = "The build report has no $Platform Game $Configuration row; Cook/Package was not run."
    } elseif ($GameStatus -ne 'Passed') {
        $CookReason = "The $Platform Game $Configuration build row is $GameStatus; Cook/Package was not run."
    } else {
        $CookResult = Invoke-ChildRunner -ScriptPath $CookRunner -Arguments @{
            Project = $Project
            EngineRoot = $EngineRoot
            Configuration = $Configuration
            OutputDirectory = $CookOutput
        } -LogPath $CookLog
        try {
            $CookRecord = Read-ChildReport $CookReportPath
            if ($CookRecord) {
                $CookReport = $CookRecord.Data
                $CookReportSha256 = $CookRecord.Sha256
            }
        } catch {
            $CookError = "Could not read Cook/Package evidence: $($_.Exception.Message)"
        }
        if ($CookReport) {
            $CookReportedStatus = [string] $CookReport.cookPackage
            if ($CookReportedStatus -notin @('Passed', 'Failed', 'Blocked')) {
                $CookProblems += "Cook/Package evidence has an unexpected status '$CookReportedStatus'."
            }
            if (-not (Test-SamePath ([string] $CookReport.project) $Project)) {
                $CookProblems += 'Cook/Package evidence does not identify the requested project.'
            }
            if (-not (Test-SamePath ([string] $CookReport.engineRoot) $EngineRoot)) {
                $CookProblems += 'Cook/Package evidence does not identify the requested engine root.'
            }
            if ([string] $CookReport.target -cne $ProjectName) {
                $CookProblems += "Cook/Package target is not '$ProjectName'."
            }
            if ([string] $CookReport.targetType -cne 'Game') {
                $CookProblems += 'Cook/Package targetType is not Game.'
            }
            if ([string] $CookReport.platform -cne $Platform) {
                $CookProblems += "Cook/Package platform is not '$Platform'."
            }
            if ([string] $CookReport.configuration -cne $Configuration) {
                $CookProblems += "Cook/Package configuration is not '$Configuration'."
            }
            if ($null -ne $CookReport.uatExitCode -and [int] $CookReport.uatExitCode -ne 0) {
                $CookProblems += 'Cook/Package evidence records a nonzero UAT exit code.'
            }
            if ($CookReportedStatus -eq 'Passed') {
                if ($null -eq $CookReport.uatExitCode) {
                    $CookProblems += 'Cook/Package Passed evidence has no UAT exit code.'
                }
                if ([string]::IsNullOrWhiteSpace([string] $CookReport.uatLauncher)) {
                    $CookProblems += 'Cook/Package Passed evidence has no UAT launcher.'
                }
                foreach ($DigestName in @('executableSha256', 'manifestSha256', 'librarySha256')) {
                    if (-not (Test-Sha256Hex ([string] $CookReport[$DigestName]))) {
                        $CookProblems += "Cook/Package $DigestName is missing or invalid."
                    }
                }
                $CookProblems += @(Get-IdentityProblems $CookReport.manifestIdentity $Configuration $ProjectName $Platform $Architecture)
                $ExpectedArchive = Join-Path (Join-Path $CookOutput 'archive') 'Windows'
                if (-not (Test-SamePath ([string] $CookReport.archiveDirectory) $ExpectedArchive)) {
                    $CookProblems += 'Cook/Package archiveDirectory is not the expected Windows archive.'
                }
                $UatLogName = [string] $CookReport.uatLog
                if ([string]::IsNullOrWhiteSpace($UatLogName) -or
                    -not (Test-Path -LiteralPath (Join-Path $CookOutput $UatLogName) -PathType Leaf)) {
                    $CookProblems += 'Cook/Package Passed evidence has no captured UAT log.'
                }
                if ($CookResult.Failed) {
                    $CookProblems += 'The Cook/Package child runner reported failure while its evidence says Passed.'
                }
            }
            if ($CookProblems.Count -gt 0) {
                $CookStatus = 'Failed'
                $CookReason = "Cook/Package evidence failed provenance validation: $($CookProblems -join ' ')"
            } else {
                $CookStatus = $CookReportedStatus
                $CookReason = if ($CookReport.reason) { $CookReport.reason }
                    elseif ($CookStatus -ne 'Passed') { "Cook/Package reported $CookStatus without a reason." }
                    else { $null }
            }
        } else {
            $CookStatus = 'Failed'
            $CookReason = @($CookResult.Error, $CookError, 'cook-package-evidence.json was not written.') |
                Where-Object { -not [string]::IsNullOrWhiteSpace($_) } |
                Select-Object -First 1
        }
    }

    $CookReportRelative = Get-EvidenceFileRelative $OutputDirectory $CookReportPath
    $CookLogRelative = Get-EvidenceFileRelative $OutputDirectory $CookLog
    $UatLogRelative = $null
    $UatLogSha256 = $null
    if ($CookReport -and -not [string]::IsNullOrWhiteSpace([string] $CookReport.uatLog)) {
        $UatLogPath = Join-Path $CookOutput ([string] $CookReport.uatLog)
        $UatLogRelative = Get-EvidenceFileRelative $OutputDirectory $UatLogPath
        $UatLogSha256 = Get-FileSha256 $UatLogPath
    }
    $CookProvenance = [ordered] @{
        kind = 'cookPackage'
        report = $CookReportRelative
        reportSha256 = $CookReportSha256
        sourceRevision = $BuildSourceRevision
        buildRow = [ordered] @{
            targetType = 'Game'
            platform = $Platform
            architecture = $Architecture
            configuration = $Configuration
            target = $ProjectName
            status = $GameStatus
            evidence = if ($GameRow) { $GameRow.evidence } else { $null }
            logSha256 = if ($GameProvenance) { $GameProvenance.logSha256 } else { $null }
        }
        uatLauncher = if ($CookReport) { $CookReport.uatLauncher } else { $null }
        uatArguments = if ($CookReport) { @($CookReport.uatArguments) } else { @() }
        uatExitCode = if ($CookReport) { $CookReport.uatExitCode } else { $null }
        uatLog = $UatLogRelative
        uatLogSha256 = $UatLogSha256
        archiveDirectory = if ($CookReport) { $CookReport.archiveDirectory } else { $null }
        manifestIdentity = if ($CookReport) { $CookReport.manifestIdentity } else { $null }
        executable = if ($CookReport) { $CookReport.executable } else { $null }
        executableSha256 = if ($CookReport) { $CookReport.executableSha256 } else { $null }
        manifest = if ($CookReport) { $CookReport.manifest } else { $null }
        manifestSha256 = if ($CookReport) { $CookReport.manifestSha256 } else { $null }
        library = if ($CookReport) { $CookReport.library } else { $null }
        librarySha256 = if ($CookReport) { $CookReport.librarySha256 } else { $null }
        verification = [ordered] @{
            verified = ($CookReport -and $CookProblems.Count -eq 0)
            reportedStatus = $CookReportedStatus
            problems = @($CookProblems)
        }
    }

    $StartupOutput = Join-Path (Join-Path $OutputDirectory 'startup') $Configuration
    $StartupReportPath = Join-Path $StartupOutput 'startup-evidence.json'
    $StartupLog = Join-Path $LogsDirectory "cold-start-$Configuration.log"
    $StartupRecord = $null
    $StartupReport = $null
    $StartupReportSha256 = $null
    $StartupStatus = 'Blocked'
    $StartupReason = $null
    $StartupReportedStatus = $null
    $StartupProblems = @()
    $ProbeRunId = $null
    $ProbeReportedStatus = if ($ProbeRequested -and $CookSupported) { 'Blocked' } else { 'NotRun' }
    $ContentProbeStatus = if ($ProbeRequested -and $CookSupported) { 'Blocked' } else { 'NotRun' }
    $ProbeReceiptRelative = $null
    $ProbeReceiptSha256 = $null

    if (-not $CookSupported) {
        $StartupStatus = 'Unsupported'
        $StartupReason = "Cold start only supports Win64/x86_64; $Platform/$Architecture is not implemented."
    } elseif ($CookStatus -ne 'Passed') {
        $StartupReason = "Cook/Package for $Platform Game $Configuration is $CookStatus; cold start was not run."
    } else {
        $StartupArguments = @{
            PackageReport = $CookReportPath
            Configuration = $Configuration
            OutputDirectory = $StartupOutput
        }
        if ($ProbeRequested) {
            do {
                $ProbeRunId = [guid]::NewGuid().ToString('N')
            } while ($ProbeRunId -cmatch '\A0{32}\z')
            $ProbeRunIds[$Configuration] = $ProbeRunId
            $StartupArguments.PackagedContentProbeRunId = $ProbeRunId
            $StartupArguments.PackagedContentProbePhase = $PackagedContentProbePhase
        }
        $StartupResult = Invoke-ChildRunner -ScriptPath $StartupRunner -Arguments $StartupArguments -LogPath $StartupLog
        $StartupError = $null
        try {
            $StartupRecord = Read-ChildReport $StartupReportPath
            if ($StartupRecord) {
                $StartupReport = $StartupRecord.Data
                $StartupReportSha256 = $StartupRecord.Sha256
            }
        } catch {
            $StartupError = "Could not read startup evidence: $($_.Exception.Message)"
        }
        if ($StartupReport) {
            $StartupReportedStatus = [string] $StartupReport.coldStart
            if ($StartupReportedStatus -notin @('Passed', 'Failed', 'Blocked')) {
                $StartupProblems += "Startup evidence has an unexpected status '$StartupReportedStatus'."
            }
            if (-not (Test-SamePath ([string] $StartupReport.packageReport) $CookReportPath)) {
                $StartupProblems += 'Startup evidence does not name the pipeline Cook/Package report.'
            }
            if ([string] $StartupReport.packageReportSha256 -cne $CookReportSha256) {
                $StartupProblems += 'Startup evidence packageReportSha256 does not match the Cook/Package report.'
            }
            $RequiresFullStartupLinkage = $StartupReportedStatus -eq 'Passed'
            if ($RequiresFullStartupLinkage -and $StartupReport.packageReportVerified -ne $true) {
                $StartupProblems += 'Startup evidence is not linked to a verified package report.'
            }
            if ([string] $StartupReport.target -cne $ProjectName) {
                $StartupProblems += "Startup target is not '$ProjectName'."
            }
            if ([string] $StartupReport.targetType -cne 'Game') {
                $StartupProblems += 'Startup targetType is not Game.'
            }
            if ([string] $StartupReport.platform -cne $Platform) {
                $StartupProblems += "Startup platform is not '$Platform'."
            }
            if ([string] $StartupReport.configuration -cne $Configuration) {
                $StartupProblems += "Startup configuration is not '$Configuration'."
            }
            $StartupProblems += @(Get-IdentityProblems $StartupReport.manifestIdentity $Configuration $ProjectName $Platform $Architecture)
            foreach ($DigestName in @('executableSha256', 'manifestSha256', 'librarySha256')) {
                $StartupDigest = [string] $StartupReport[$DigestName]
                $CookDigest = if ($CookReport) { [string] $CookReport[$DigestName] } else { $null }
                if (-not (Test-Sha256Hex $StartupDigest)) {
                    if ($RequiresFullStartupLinkage) {
                        $StartupProblems += "Startup $DigestName is missing or invalid."
                    }
                } elseif ($StartupDigest -cne $CookDigest) {
                    $StartupProblems += "Startup $DigestName does not match the Cook/Package report."
                }
            }

            $ProbeReportedStatus = [string] $StartupReport.contentProbe
            if ($ProbeRequested) {
                if ($ProbeReportedStatus -notin @('Passed', 'Failed', 'Blocked')) {
                    $StartupProblems += "Packaged content probe has an unexpected status '$ProbeReportedStatus'."
                    $ProbeReportedStatus = 'Failed'
                }
                if ([string] $StartupReport.contentProbeRunId -cne $ProbeRunId) {
                    $StartupProblems += 'Packaged content probe run ID does not match the generated run ID.'
                }
                if ([string] $StartupReport.contentProbePhase -cne $PackagedContentProbePhase) {
                    $StartupProblems += 'Packaged content probe phase does not match the requested phase.'
                }
                if ($StartupReportedStatus -eq 'Passed' -and $ProbeReportedStatus -ne 'Passed') {
                    $StartupProblems += 'Cold start is Passed but the requested packaged content probe is not Passed.'
                }
                if ($StartupReportedStatus -eq 'Blocked' -and $ProbeReportedStatus -ne 'Blocked') {
                    $StartupProblems += 'Cold start is Blocked but the requested packaged content probe is not Blocked.'
                }
                if ($ProbeReportedStatus -in @('Passed', 'Failed')) {
                    $ProbeReceiptName = [string] $StartupReport.contentProbeReceipt
                    if ([string]::IsNullOrWhiteSpace($ProbeReceiptName)) {
                        $StartupProblems += 'Packaged content probe receipt path is missing.'
                    } else {
                        $ProbeReceiptPath = Join-Path $StartupOutput $ProbeReceiptName
                        if (-not (Test-Path -LiteralPath $ProbeReceiptPath -PathType Leaf)) {
                            $StartupProblems += 'Packaged content probe receipt file is missing.'
                        } else {
                            $ProbeReceiptRelative = Get-EvidenceFileRelative $OutputDirectory $ProbeReceiptPath
                            $ProbeReceiptSha256 = Get-FileSha256 $ProbeReceiptPath
                        }
                    }
                }
            } else {
                if ($ProbeReportedStatus -ne 'NotRun') {
                    $StartupProblems += "Packaged content probe is '$ProbeReportedStatus' although it was not requested."
                    $ProbeReportedStatus = 'Failed'
                }
                if (-not [string]::IsNullOrWhiteSpace([string] $StartupReport.contentProbeRunId) -or
                    -not [string]::IsNullOrWhiteSpace([string] $StartupReport.contentProbePhase)) {
                    $StartupProblems += 'Startup evidence records a content probe ID or phase although none was requested.'
                }
            }

            if ($StartupReportedStatus -eq 'Passed') {
                foreach ($ReceiptName in @('entryProbe', 'hostStartup')) {
                    $ReceiptRelative = [string] $StartupReport[$ReceiptName]
                    if ([string]::IsNullOrWhiteSpace($ReceiptRelative) -or
                        -not (Test-Path -LiteralPath (Join-Path $StartupOutput $ReceiptRelative) -PathType Leaf)) {
                        $StartupProblems += "Passed startup is missing its $ReceiptName receipt."
                    }
                }
                $LibraryRelative = [string] $StartupReport.library
                $ExpectedLoadedLibrary = if ([string]::IsNullOrWhiteSpace($LibraryRelative)) { $null }
                    else { Join-Path $StartupOutput $LibraryRelative }
                if (-not (Test-SamePath ([string] $StartupReport.loadedLibraryPath) $ExpectedLoadedLibrary)) {
                    $StartupProblems += 'Loaded DLL path does not match the copied manifest DLL.'
                }
                if ($StartupResult.Failed) {
                    $StartupProblems += 'The startup child runner reported failure while its evidence says Passed.'
                }
            }

            if ($StartupProblems.Count -gt 0) {
                $StartupStatus = 'Failed'
                $StartupReason = "Startup evidence failed provenance validation: $($StartupProblems -join ' ')"
            } else {
                $StartupStatus = $StartupReportedStatus
                $StartupReason = if ($StartupReport.reason) { $StartupReport.reason }
                    elseif ($StartupStatus -ne 'Passed') { "Cold start reported $StartupStatus without a reason." }
                    else { $null }
            }
            $ContentProbeStatus = $ProbeReportedStatus
        } else {
            $StartupStatus = 'Failed'
            $StartupReason = @($StartupResult.Error, $StartupError, 'startup-evidence.json was not written.') |
                Where-Object { -not [string]::IsNullOrWhiteSpace($_) } |
                Select-Object -First 1
            if ($ProbeRequested) {
                $ProbeReportedStatus = 'Failed'
                $ContentProbeStatus = 'Failed'
            }
        }
    }

    $StartupReportRelative = Get-EvidenceFileRelative $OutputDirectory $StartupReportPath
    $StartupLogRelative = Get-EvidenceFileRelative $OutputDirectory $StartupLog
    $EntryProbeRelative = $null
    $EntryProbeSha256 = $null
    $HostStartupRelative = $null
    $HostStartupSha256 = $null
    $GameLogRelative = $null
    $GameLogSha256 = $null
    if ($StartupReport) {
        $EntryProbeName = [string] $StartupReport.entryProbe
        if (-not [string]::IsNullOrWhiteSpace($EntryProbeName)) {
            $EntryProbePath = Join-Path $StartupOutput $EntryProbeName
            $EntryProbeRelative = Get-EvidenceFileRelative $OutputDirectory $EntryProbePath
            $EntryProbeSha256 = Get-FileSha256 $EntryProbePath
        }
        $HostStartupName = [string] $StartupReport.hostStartup
        if (-not [string]::IsNullOrWhiteSpace($HostStartupName)) {
            $HostStartupPath = Join-Path $StartupOutput $HostStartupName
            $HostStartupRelative = Get-EvidenceFileRelative $OutputDirectory $HostStartupPath
            $HostStartupSha256 = Get-FileSha256 $HostStartupPath
        }
        $GameLogName = [string] $StartupReport.gameLog
        if (-not [string]::IsNullOrWhiteSpace($GameLogName)) {
            $GameLogPath = Join-Path $StartupOutput $GameLogName
            $GameLogRelative = Get-EvidenceFileRelative $OutputDirectory $GameLogPath
            $GameLogSha256 = Get-FileSha256 $GameLogPath
        }
    }
    $StartupProvenance = [ordered] @{
        kind = 'coldStart'
        report = $StartupReportRelative
        reportSha256 = $StartupReportSha256
        sourceRevision = $BuildSourceRevision
        packageReport = $CookReportRelative
        packageReportSha256 = $CookReportSha256
        packageReportVerified = if ($StartupReport) { $StartupReport.packageReportVerified } else { $false }
        manifestIdentity = if ($StartupReport) { $StartupReport.manifestIdentity } else { $null }
        executable = if ($StartupReport) { $StartupReport.executable } else { $null }
        executableSha256 = if ($StartupReport) { $StartupReport.executableSha256 } else { $null }
        manifest = if ($StartupReport) { $StartupReport.manifest } else { $null }
        manifestSha256 = if ($StartupReport) { $StartupReport.manifestSha256 } else { $null }
        library = if ($StartupReport) { $StartupReport.library } else { $null }
        librarySha256 = if ($StartupReport) { $StartupReport.librarySha256 } else { $null }
        loadedLibraryPath = if ($StartupReport) { $StartupReport.loadedLibraryPath } else { $null }
        processId = if ($StartupReport) { $StartupReport.processId } else { $null }
        processExitCode = if ($StartupReport) { $StartupReport.processExitCode } else { $null }
        stoppedByRunner = if ($StartupReport) { $StartupReport.stoppedByRunner } else { $false }
        contentProbe = [ordered] @{
            requested = $ProbeRequested
            runId = $ProbeRunId
            phase = if ($ProbeRequested) { $PackagedContentProbePhase } else { $null }
            reportedStatus = $ProbeReportedStatus
            status = $ContentProbeStatus
            receipt = $ProbeReceiptRelative
            receiptSha256 = $ProbeReceiptSha256
        }
        entryProbe = $EntryProbeRelative
        entryProbeSha256 = $EntryProbeSha256
        hostStartup = $HostStartupRelative
        hostStartupSha256 = $HostStartupSha256
        gameLog = $GameLogRelative
        gameLogSha256 = $GameLogSha256
        verification = [ordered] @{
            verified = ($StartupReport -and $StartupProblems.Count -eq 0)
            reportedStatus = $StartupReportedStatus
            problems = @($StartupProblems)
        }
    }

    $Rows += [ordered] @{
        step = 'cookPackage'
        target = $ProjectName
        targetType = 'Game'
        platform = $Platform
        architecture = $Architecture
        configuration = $Configuration
        status = $CookStatus
        reason = $CookReason
        report = $CookReportRelative
        log = $CookLogRelative
        provenance = $CookProvenance
    }
    $Rows += [ordered] @{
        step = 'coldStart'
        target = $ProjectName
        targetType = 'Game'
        platform = $Platform
        architecture = $Architecture
        configuration = $Configuration
        status = $StartupStatus
        reason = $StartupReason
        contentProbe = $ContentProbeStatus
        report = $StartupReportRelative
        log = $StartupLogRelative
        provenance = $StartupProvenance
    }
}

# Build the outside-scope view from the declaration, not from hand-written
# literals. A declaration row is covered when this run actually built it or
# composed its Cook/Package and cold-start step; everything else keeps the
# declared NotRun/Unsupported status.
$Declaration = @(Get-RurealReleaseTargetMatrix)
$CoveredKeys = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach ($BuildRow in $BuildRows) {
    $null = $CoveredKeys.Add("$Platform|$Architecture|$($BuildRow.targetType)|$($BuildRow.configuration)")
}
foreach ($Row in $Rows) {
    $null = $CoveredKeys.Add("$Platform|$Architecture|$($Row.targetType)|$($Row.configuration)")
}
$OutsideScope = @(
    foreach ($Declared in $Declaration) {
        if ($CoveredKeys.Contains($Declared.key)) {
            continue
        }
        $Scope = if ($Declared.dimension -eq 'TargetType') { $Declared.targetType }
            elseif ($Declared.dimension -eq 'Architecture') { 'Arm64' }
            else { $Declared.platform }
        [ordered] @{
            scope = $Scope
            dimension = $Declared.dimension
            platform = $Declared.platform
            architecture = $Declared.architecture
            targetType = $Declared.targetType
            configuration = $Declared.configuration
            status = $Declared.status
            reason = $Declared.reason
            evidence = $null
        }
    }
    [ordered] @{
        scope = 'Editor Cook/Package and cold start'
        dimension = 'TargetType'
        platform = $Platform
        architecture = $Architecture
        targetType = 'Editor'
        configuration = $null
        status = 'NotRun'
        reason = 'The pipeline cooks, packages and starts only the Game target; Editor UBT evidence is in buildMatrix.'
        evidence = $null
    }
)

# Compose the aggregate result fail-closed: a row that cannot be recognized, or
# a startup row whose probe expectation is not satisfied, is Failed rather than
# being silently treated as Blocked or Passed.
foreach ($Row in $Rows) {
    $ReportedRowStatus = [string] $Row.status
    if ($ReportedRowStatus -notin @('Passed', 'Failed', 'Blocked', 'Unsupported')) {
        $Row.status = 'Failed'
        $Row.reason = "Row status '$ReportedRowStatus' is not recognized."
    }
    if ($Row.step -eq 'coldStart') {
        $Requested = [bool] $Row.provenance.contentProbe.requested
        $ProbeStatus = [string] $Row.contentProbe
        if ($Row.status -eq 'Unsupported') {
            # An unsupported cold start never launches the probe. Keep NotRun
            # even when the caller requested the probe; do not invent a result.
            $Row.contentProbe = 'NotRun'
        } elseif ($Requested) {
            if ($ProbeStatus -notin @('Passed', 'Failed', 'Blocked')) {
                $Row.status = 'Failed'
                $Row.contentProbe = 'Failed'
                $Row.reason = "Packaged content probe status '$ProbeStatus' is not recognized."
            } elseif ($Row.status -eq 'Passed' -and $ProbeStatus -ne 'Passed') {
                $Row.status = 'Failed'
                $Row.reason = 'Cold start cannot pass while the requested packaged content probe is not Passed.'
            }
        } elseif ($ProbeStatus -ne 'NotRun') {
            $Row.status = 'Failed'
            $Row.contentProbe = 'Failed'
            $Row.reason = 'Cold-start row records a packaged content probe result although none was requested.'
        }
    }
}

$NonPassedRows = @($Rows | Where-Object { $_.status -ne 'Passed' })
$FailedRows = @($Rows | Where-Object { $_.status -eq 'Failed' })
$UnrecognizedRows = @($Rows | Where-Object { $_.status -notin @('Passed', 'Failed', 'Blocked', 'Unsupported') })
if ($BuildStatus -eq 'Failed' -or $FailedRows.Count -gt 0 -or $UnrecognizedRows.Count -gt 0) {
    $PipelineResult = 'Failed'
} elseif ($BuildStatus -eq 'Blocked' -or $NonPassedRows.Count -gt 0) {
    $PipelineResult = 'Blocked'
} else {
    $PipelineResult = 'Passed'
}

$Reasons = @()
if ($BuildStatus -ne 'Passed') {
    $Reasons += "Clean build ${BuildStatus}: $BuildReason"
}
foreach ($Row in $NonPassedRows) {
    $Reasons += "$($Row.step) $($Row.configuration) $($Row.status): $($Row.reason)"
}
$PipelineReason = if ($Reasons.Count -eq 0) { $null } else { $Reasons -join ' ' }

$Summary = [ordered] @{
    schemaVersion = 3
    generatedAtUtc = [DateTime]::UtcNow.ToString('o')
    project = $Project
    projectName = $ProjectName
    pluginRoot = $PluginRoot
    engineRoot = $EngineRoot
    engineVersion = if ($BuildReport) { $BuildReport.engineVersion } else { $null }
    buildLauncher = if ($BuildReport) { $BuildReport.buildLauncher } else { $null }
    outputDirectory = $OutputDirectory
    sourceRevision = $BuildSourceRevision
    configurations = @('Development', 'Shipping')
    platform = $Platform
    architecture = $Architecture
    targetMatrix = @($Declaration)
    provenance = [ordered] @{
        kind = 'releasePipeline'
        sourceRevision = $BuildSourceRevision
        build = [ordered] @{
            report = $BuildReportRelative
            reportSha256 = $BuildReportSha256
            inputsClean = $CleanInputs
            verified = $CleanVerified
            reportedVerified = $ReportedCleanVerified
            observedAtUtc = $CleanObservedAtUtc
        }
        contentProbe = [ordered] @{
            requested = $ProbeRequested
            phase = if ($ProbeRequested) { $PackagedContentProbePhase } else { $null }
            runIds = $ProbeRunIds
        }
    }
    cleanBuild = $CleanBuild
    cleanBuildVerified = $CleanVerified
    buildMatrix = @($BuildRows)
    rows = @($Rows)
    outsideScope = @($OutsideScope)
    result = $PipelineResult
    reason = $PipelineReason
    note = 'Orchestrates the existing runners without cleaning or authenticating their inputs. Every executed row records the child report digest and checked identity. Blocked means a prerequisite or prior row did not pass and the action was not run; Failed means the action ran or its evidence was present but did not meet the evidence requirements, including provenance mismatches; Unsupported means the composed child runners do not implement that target identity; NotRun is outside this pipeline scope.'
}
$SummaryPath = Join-Path $OutputDirectory 'release-pipeline-evidence.json'
$Summary | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $SummaryPath -Encoding utf8
Write-Host "Release pipeline evidence: $SummaryPath"

if ($PipelineResult -ne 'Passed') {
    throw "Release pipeline $PipelineResult. See $SummaryPath."
}
