#Requires -Version 7.0
<#
.SYNOPSIS
    Collects M5-05 Cook/Package evidence for one Win64 RurealTemplate Game on UE 5.8.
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
    [Parameter(Mandatory)] [string] $OutputDirectory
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

$Target = 'RurealTemplate'
$Module = 'rureal_template'
$Profile = if ($Configuration -eq 'Shipping') { 'release' } else { 'debug' }
$StageRoot = Join-Path $OutputDirectory 'stage'
$ArchiveRoot = Join-Path $OutputDirectory 'archive'
$WindowsArchive = Join-Path $ArchiveRoot 'Windows'
$LogName = 'uat.log'
$LogPath = Join-Path $OutputDirectory $LogName
$ReportPath = Join-Path $OutputDirectory 'cook-package-evidence.json'
$Report = [ordered] @{
    project = $Project
    engineRoot = $EngineRoot
    engineVersion = $null
    target = $Target
    targetType = 'Game'
    platform = 'Win64'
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
    if (-not $IsWindows -or [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
        throw 'This runner requires x64 PowerShell on Windows.'
    }
    $Project = Resolve-FileSystemPath $Project
    $EngineRoot = Resolve-FileSystemPath $EngineRoot
    $Report.project = $Project
    $Report.engineRoot = $EngineRoot
    $RunUAT = Join-Path $EngineRoot 'Build/BatchFiles/RunUAT.bat'
    $Report.uatLauncher = $RunUAT
    if ([IO.Path]::GetFileName($Project) -ne "$Target.uproject" -or
        -not (Test-Path -LiteralPath $Project -PathType Leaf)) {
        throw "Expected a $Target.uproject fixture: $Project"
    }
    if (-not (Test-Path -LiteralPath $RunUAT -PathType Leaf)) {
        throw "UAT launcher not found: $RunUAT"
    }
    # RunUAT.bat forwards these paths through cmd.exe; reject shell metacharacters.
    foreach ($Path in @($Project, $EngineRoot, $OutputDirectory)) {
        if ($Path -match '[%!"^&|<>\r\n]') {
            throw "Unsupported character in a RunUAT path: $Path"
        }
    }
    $VersionPath = Join-Path $EngineRoot 'Build/Build.version'
    $Report.engineVersion = Get-Content -LiteralPath $VersionPath -Raw | ConvertFrom-Json
    if ($Report.engineVersion.MajorVersion -ne 5 -or $Report.engineVersion.MinorVersion -ne 8) {
        throw "Expected UE 5.8; see $VersionPath."
    }

    $UatArguments = @(
        'BuildCookRun', "-project=$Project", "-target=$Target", '-platform=Win64',
        "-clientconfig=$Configuration", '-cook', '-allmaps', '-nobuild', '-stage', '-pak', '-archive',
        "-stagingdirectory=$StageRoot", "-archivedirectory=$ArchiveRoot", '-unattended', '-nop4', '-utf8output'
    )
    $Report.uatArguments = $UatArguments
    $Report.cookPackage = 'Failed'
    Write-Host "Cooking and packaging $Target Win64 $Configuration"
    & $RunUAT @UatArguments 2>&1 | Tee-Object -FilePath $LogPath | Out-Host
    $Report.uatExitCode = $LASTEXITCODE
    if ($Report.uatExitCode -ne 0) {
        throw "RunUAT.bat exited with code $($Report.uatExitCode)."
    }
    if (-not (Test-Path -LiteralPath $LogPath -PathType Leaf) -or (Get-Item -LiteralPath $LogPath).Length -eq 0) {
        throw 'UAT reported success, but no output was captured.'
    }

    $GameDirectory = Join-Path $WindowsArchive $Target
    $BinaryDirectory = Join-Path $GameDirectory 'Binaries/Win64'
    $RuntimeDirectory = Join-Path $GameDirectory 'Binaries/Rust/Win64'
    $PaksDirectory = Join-Path $GameDirectory 'Content/Paks'
    foreach ($Directory in @($BinaryDirectory, $RuntimeDirectory, $PaksDirectory)) {
        Assert-NoReparseAncestor $Directory
        if (-not (Test-Path -LiteralPath $Directory -PathType Container)) {
            throw "Expected an archive directory: $Directory"
        }
    }

    # Check the same inner executable and runtime identity consumed by the startup runner.
    $ExecutableName = if ($Configuration -eq 'Shipping') { "$Target-Win64-Shipping.exe" } else { "$Target.exe" }
    $Executable = Get-ArchiveFile (Join-Path $BinaryDirectory $ExecutableName)
    $Report.executable = [IO.Path]::GetRelativePath($OutputDirectory, $Executable.FullName)
    $Report.executableSha256 = (Get-FileHash -LiteralPath $Executable.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $InventoryExtensions = [ordered] @{ pakInventory = @('.pak'); ioStoreInventory = @('.utoc', '.ucas') }
    $ContentFiles = @(Get-ChildItem -LiteralPath $PaksDirectory -File -Force -Recurse)
    foreach ($Inventory in $InventoryExtensions.Keys) {
        [string[]] $Paths = @($ContentFiles | Where-Object Extension -In $InventoryExtensions[$Inventory] |
            ForEach-Object { [IO.Path]::GetRelativePath($WindowsArchive, $_.FullName).Replace('\', '/') })
        if ($Inventory -eq 'pakInventory' -and $Paths.Count -eq 0) {
            throw "No .pak files in $PaksDirectory."
        }
        [Array]::Sort($Paths, [StringComparer]::Ordinal)
        $Report[$Inventory] = @(
            foreach ($Path in $Paths) {
                $FullPath = Join-Path $WindowsArchive $Path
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
            [IO.Path]::GetRelativePath($OutputDirectory, (Join-Path $WindowsArchive $Pak.path))
        }
    )

    $Manifests = @(Get-ChildItem -LiteralPath $RuntimeDirectory -File -Force -Filter '*RurealLoad.json')
    $ExpectedNames = @("$Module.$Configuration.Game.RurealLoad.json", "$Module.RurealLoad.json")
    $Manifests = @($Manifests | Where-Object { $_.Name -in $ExpectedNames })
    if ($Manifests.Count -ne 1) {
        throw "Expected exactly one $Module load manifest for $Configuration Game in the archived Win64 runtime directory."
    }
    $ManifestFile = Get-ArchiveFile $Manifests[0].FullName
    $Report.manifest = [IO.Path]::GetRelativePath($OutputDirectory, $ManifestFile.FullName)
    $Report.manifestSha256 = (Get-FileHash -LiteralPath $ManifestFile.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $Manifest = Get-Content -LiteralPath $ManifestFile.FullName -Raw | ConvertFrom-Json -AsHashtable
    $Identity = $Manifest.identity
    $Report.manifestIdentity = $Identity
    if ($Manifest.schemaVersion -ne 2 -or $Manifest.name -cne $Module -or
        $Identity.module -cne $Module -or $Identity.targetName -ne $Target -or
        $Identity.targetType -ne 'Game' -or $Identity.platform -ne 'Win64' -or
        $Identity.arch -ne 'x86_64' -or $Identity.configuration -ne $Configuration -or $Identity.profile -ne $Profile) {
        throw "Manifest does not identify $Module for $Target Win64 x86_64 $Configuration Game ($Profile)."
    }
    if ($Manifest.library -isnot [string] -or $Manifest.library -cnotmatch '\Arureal_template-[0-9a-f]{16}\.dll\z' -or
        $Manifest.libraryHash -isnot [string] -or $Manifest.libraryHash -cnotmatch '\Asha256:[0-9a-f]{64}\z') {
        throw 'Expected a versioned fixture DLL basename and its declared SHA-256 in the manifest.'
    }
    $Library = Get-ArchiveFile (Join-Path $RuntimeDirectory $Manifest.library)
    $Report.library = [IO.Path]::GetRelativePath($OutputDirectory, $Library.FullName)
    $Report.librarySha256 = (Get-FileHash -LiteralPath $Library.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Manifest.libraryHash -cne "sha256:$($Report.librarySha256)") {
        throw 'The archived DLL does not match its manifest SHA-256.'
    }

    $Report.archiveDirectory = $WindowsArchive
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
