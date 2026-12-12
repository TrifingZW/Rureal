#Requires -Version 7.0
<#
.SYNOPSIS
    Collects M5-05 Cook/Package evidence for one previously built UE 5.8 target.
.DESCRIPTION
    Pass EngineRoot as the Engine directory and OutputDirectory as a new directory.
    Runs UAT BuildCookRun and checks the archive without launching it. Does not
    clean the fixture or certify that the build began from clean inputs.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Project,
    [Parameter(Mandatory)] [string] $EngineRoot,
    [Parameter(Mandatory)] [ValidateSet('Development', 'Shipping')] [string] $Configuration,
    [Parameter(Mandatory)] [string] $OutputDirectory,
    [ValidateSet('Win64', 'Mac', 'Linux', 'LinuxArm64')] [string] $Platform = 'Win64',
    [ValidateSet('x86_64', 'arm64')] [string] $Architecture = 'x86_64',
    [ValidateSet('Game', 'Client', 'Server')] [string] $TargetType = 'Game',
    [string] $Module = 'rureal_template'
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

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
            throw "Reparse points are not supported in evidence or archive paths: $($Directory.FullName)"
        }
    }
}

function Get-ArchiveFile([string] $Path) {
    $File = Get-Item -LiteralPath $Path -Force
    if ($File -isnot [IO.FileInfo] -or $File.Length -eq 0 -or
        ($File.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a nonempty regular archive file: $Path"
    }
    return $File
}

$OutputDirectory = Resolve-FileSystemPath $OutputDirectory
Assert-NoReparseAncestor $OutputDirectory
if (Test-Path -LiteralPath $OutputDirectory) {
    throw "OutputDirectory already exists: $OutputDirectory"
}
$null = New-Item -ItemType Directory -Path $OutputDirectory

. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseTargetDeployment.ps1')
$ReleaseHost = Get-RurealReleaseHost
$ProjectName = [IO.Path]::GetFileNameWithoutExtension($Project)
$Spec = Get-RurealReleaseTarget $ProjectName $Platform $Architecture $TargetType $Configuration $Module
$Target = $Spec.target
$Platform = $Spec.platform
$TargetType = $Spec.targetType
$Configuration = $Spec.configuration
$StageRoot = Join-Path $OutputDirectory 'stage'
$ArchiveRoot = Join-Path $OutputDirectory 'archive'
$TargetArchive = Join-Path $ArchiveRoot $Spec.archiveName
$LogName = 'uat.log'
$LogPath = Join-Path $OutputDirectory $LogName
$ReportPath = Join-Path $OutputDirectory 'cook-package-evidence.json'
$Report = [ordered] @{
    project = $Project
    engineRoot = $EngineRoot
    engineVersion = $null
    target = $Target
    targetType = $TargetType
    platform = $Platform
    architecture = $Spec.architecture
    targetTriple = $Spec.targetTriple
    projectName = $ProjectName
    module = $Module
    buildDeployment = $null
    configuration = $Configuration
    uatLauncher = $null
    uatArguments = @()
    uatExitCode = $null
    uatLog = $null
    cookPackage = 'Blocked'
    reason = $null
    cleanBuildVerified = $false
    ubtMatrix = 'NotRun'
    coldStart = 'NotRun'
    contentProbe = 'NotRun'
    archiveDirectory = $null
    executable = $null
    executableSha256 = $null
    pakFiles = @()
    pakInventory = @()
    ioStoreInventory = @()
    manifest = $null
    manifestSha256 = $null
    manifestIdentity = $null
    library = $null
    librarySha256 = $null
}

try {
    if ($ReleaseHost.platform -eq 'Unknown') { throw 'Unsupported UAT host.' }
    $Project = Resolve-FileSystemPath $Project
    $EngineRoot = Resolve-FileSystemPath $EngineRoot
    $Report.project = $Project
    $Report.engineRoot = $EngineRoot
    $RunUAT = Join-Path $EngineRoot $ReleaseHost.uat
    $Report.uatLauncher = $RunUAT
    if ([IO.Path]::GetFileName($Project) -cne "$ProjectName.uproject" -or
        -not (Test-Path -LiteralPath $Project -PathType Leaf)) {
        throw "Expected a $ProjectName.uproject fixture: $Project"
    }
    if (-not (Test-Path -LiteralPath $RunUAT -PathType Leaf)) {
        throw "UAT launcher not found: $RunUAT"
    }
    # RunUAT.bat forwards these paths through cmd.exe; reject shell metacharacters.
    foreach ($Path in @($Project, $EngineRoot, $OutputDirectory)) {
        if ($IsWindows -and $Path -match '[%!"^&|<>\r\n]') {
            throw "Unsupported character in a RunUAT path: $Path"
        }
    }
    $VersionPath = Join-Path $EngineRoot 'Build/Build.version'
    $Report.engineVersion = Get-Content -LiteralPath $VersionPath -Raw | ConvertFrom-Json
    if ($Report.engineVersion.MajorVersion -ne 5 -or $Report.engineVersion.MinorVersion -ne 8) {
        throw "Expected UE 5.8; see $VersionPath."
    }

    $Report.buildDeployment = Get-RurealReleaseDeployment (Split-Path -Parent $Project) $Spec
    # UE 5.8 ProjectParams has separate ClientArchitecture and ServerArchitecture.
    # Never rebuild the target inside UAT: this row must package the recorded UBT bytes.
    $UatArguments = @('BuildCookRun', "-project=$Project", "-target=$Target", "-platform=$Platform")
    if ($TargetType -eq 'Server') {
        $UatArguments += @('-server', '-noclient', "-serverplatform=$Platform", "-serverconfig=$Configuration",
            "-serverarchitecture=$($Spec.ueArchitecture)")
    } else {
        if ($TargetType -eq 'Client') { $UatArguments += '-client' }
        $UatArguments += @("-clientconfig=$Configuration", "-clientarchitecture=$($Spec.ueArchitecture)")
    }
    $UatArguments += @('-cook', '-allmaps', '-nobuild', '-stage', '-pak', '-archive',
        "-stagingdirectory=$StageRoot", "-archivedirectory=$ArchiveRoot", '-unattended', '-nop4', '-utf8output')
    $Report.uatArguments = $UatArguments
    $Report.cookPackage = 'Failed'
    Write-Host "Cooking and packaging $Target $Platform $Architecture $Configuration"
    & $RunUAT @UatArguments 2>&1 | Tee-Object -FilePath $LogPath | Out-Host
    $Report.uatExitCode = $LASTEXITCODE
    if ($Report.uatExitCode -ne 0) {
        throw "$RunUAT exited with code $($Report.uatExitCode)."
    }
    if (-not (Test-Path -LiteralPath $LogPath -PathType Leaf) -or (Get-Item -LiteralPath $LogPath).Length -eq 0) {
        throw 'UAT reported success, but no output was captured.'
    }

    $Layout = Get-RurealReleaseArchiveLayout $TargetArchive $Spec
    $GameDirectory = $Layout.project
    $BinaryDirectory = Split-Path -Parent $Layout.executable
    $RuntimeDirectory = Join-Path $GameDirectory $Spec.runtimeRelative
    $PaksDirectory = Join-Path $GameDirectory 'Content/Paks'
    foreach ($Directory in @($BinaryDirectory, $RuntimeDirectory, $PaksDirectory)) {
        Assert-NoReparseAncestor $Directory
        if (-not (Test-Path -LiteralPath $Directory -PathType Container)) {
            throw "Expected an archive directory: $Directory"
        }
    }

    # Check the same inner executable and runtime identity consumed by the startup runner.
    $Executable = Get-ArchiveFile $Layout.executable
    $Report.executable = [IO.Path]::GetRelativePath($OutputDirectory, $Executable.FullName)
    $Report.executableSha256 = (Get-FileHash -LiteralPath $Executable.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $InventoryExtensions = [ordered] @{ pakInventory = @('.pak'); ioStoreInventory = @('.utoc', '.ucas') }
    $ContentFiles = @(Get-ChildItem -LiteralPath $PaksDirectory -File -Force -Recurse)
    foreach ($Inventory in $InventoryExtensions.Keys) {
        [string[]] $Paths = @($ContentFiles | Where-Object Extension -In $InventoryExtensions[$Inventory] |
            ForEach-Object { [IO.Path]::GetRelativePath($TargetArchive, $_.FullName).Replace('\', '/') })
        if ($Inventory -eq 'pakInventory' -and $Paths.Count -eq 0) {
            throw "No .pak files in $PaksDirectory."
        }
        [Array]::Sort($Paths, [StringComparer]::Ordinal)
        $Report[$Inventory] = @(
            foreach ($Path in $Paths) {
                $FullPath = Join-Path $TargetArchive $Path
                Assert-NoReparseAncestor ([IO.Path]::GetDirectoryName($FullPath))
                $File = Get-ArchiveFile $FullPath
                [ordered] @{
                    path = $Path
                    sha256 = (Get-FileHash -LiteralPath $File.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
                }
            }
        )
    }
    $Report.pakFiles = @(
        foreach ($Pak in $Report.pakInventory) {
            [IO.Path]::GetRelativePath($OutputDirectory, (Join-Path $TargetArchive $Pak.path))
        }
    )

    $Deployment = Get-RurealReleaseDeployment $GameDirectory $Spec -Archive
    foreach ($File in @('manifest', 'library')) {
        $Report[$File] = [IO.Path]::GetRelativePath($OutputDirectory, $Deployment[$File])
        $Digest = "${File}Sha256"
        $Report[$Digest] = $Deployment[$Digest]
        if ($Deployment[$Digest] -cne $Report.buildDeployment[$Digest]) {
            throw "Archived $File differs from the UBT deployment for $($Spec.key)."
        }
    }
    $Report.manifestIdentity = $Deployment.manifestIdentity
    $Report.archiveDirectory = $TargetArchive
    $Report.cookPackage = 'Passed'
} catch {
    $Report.reason = $_.Exception.Message
} finally {
    if (Test-Path -LiteralPath $LogPath -PathType Leaf) {
        $Report.uatLog = $LogName
    }
    $Report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ReportPath -Encoding utf8
    Write-Host "Cook/Package evidence: $ReportPath"
}

if ($Report.cookPackage -ne 'Passed') {
    throw "Cook/Package $($Report.cookPackage): $($Report.reason) See $ReportPath."
}
