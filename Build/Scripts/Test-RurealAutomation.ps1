#requires -Version 7.0
# Builds the version-controlled test fixtures, runs a Rureal automation filter,
# and removes the temporary fixture DLL/manifests in finally.
param(
    [string]$Project = '',
    [string]$Filter = 'Rureal',
    [string]$Editor = '',
    [string]$Target = 'RurealExampleEditor',
    [string]$Configuration = 'Development',
    [string]$Platform = 'Win64',
    [string]$Architecture = 'x86_64',
    [string]$LogPath = '',
    [switch]$SkipBenchmarkFixture,
    [switch]$KeepFixtures
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$PluginRoot = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($PSScriptRoot, '..', '..'))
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
if ([string]::IsNullOrWhiteSpace($Editor)) {
    $Descriptor = Get-Content -LiteralPath $Project -Raw | ConvertFrom-Json -AsHashtable
    $Association = [string]$Descriptor['EngineAssociation']
    if ([string]::IsNullOrWhiteSpace($Association)) {
        throw "EngineAssociation is missing in $Project; pass -Editor explicitly."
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
        throw "EngineAssociation '$Association' is not registered; pass -Editor explicitly."
    }
    $Editor = Join-Path $EngineRoot 'Engine/Binaries/Win64/UnrealEditor-Cmd.exe'
}
if (-not (Test-Path -LiteralPath $Editor -PathType Leaf)) {
    throw "UnrealEditor-Cmd not found: $Editor"
}
if ([string]::IsNullOrWhiteSpace($LogPath)) {
    $LogPath = [System.IO.Path]::Combine($ProjectDir, 'Saved', 'Logs', 'RurealAutomationFixtures.log')
}
$LogDirectory = [System.IO.Path]::GetDirectoryName($LogPath)
if (-not (Test-Path -LiteralPath $LogDirectory -PathType Container)) {
    [void][System.IO.Directory]::CreateDirectory($LogDirectory)
}
$Metadata = [System.IO.Path]::Combine(
    $ProjectDir, 'Intermediate', 'Build', $Platform, 'x64', $Target, $Configuration,
    'TargetMetadata.json')
if (-not (Test-Path -LiteralPath $Metadata -PathType Leaf)) {
    throw "UBT target metadata not found; build $Target first: $Metadata"
}

$Fixtures = @(
    [pscustomobject]@{
        Name = 'rureal_test_fixtures'
        Manifest = [System.IO.Path]::Combine(
            $PluginRoot, 'Tests', 'Fixtures', 'Rust', 'rureal_test_fixtures', 'Cargo.toml')
    }
)
if (-not $SkipBenchmarkFixture) {
    $Fixtures += [pscustomobject]@{
        Name = 'rureal_benchmark'
        Manifest = [System.IO.Path]::Combine(
            $PluginRoot, 'Tests', 'Fixtures', 'Rust', 'rureal_benchmark', 'Cargo.toml')
    }
}

$Binaries = [System.IO.Path]::Combine($ProjectDir, 'Binaries', 'Rust', 'Win64')
$Staged = [System.Collections.Generic.List[string]]::new()

function Invoke-StageFixture {
    param([Parameter(Mandatory)][string]$ManifestPath)
    if (-not (Test-Path -LiteralPath $ManifestPath -PathType Leaf)) {
        throw "Fixture manifest not found: $ManifestPath"
    }
    $stageOptions = @()
    if (-not $KeepFixtures) {
        $stageOptions += '--temporary-fixture'
    }
    Push-Location -LiteralPath $PluginRust
    try {
        & cargo xtask stage --manifest $ManifestPath --project $Project --target $Target `
            --target-type Editor --configuration $Configuration --platform $Platform `
            --architecture $Architecture --ubt-metadata $Metadata --versioned --offline @stageOptions
        if ($LASTEXITCODE -ne 0) {
            throw "Fixture staging failed ($LASTEXITCODE): $ManifestPath"
        }
    }
    finally {
        Pop-Location
    }
}

function Remove-StagedFixture {
    param([Parameter(Mandatory)][string]$ModuleName)
    $manifestPath = [System.IO.Path]::Combine(
        $Binaries, "$ModuleName.$Configuration.Editor.RurealLoad.json")
    if (Test-Path -LiteralPath $manifestPath -PathType Leaf) {
        try {
            $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
            if ($manifest.library) {
                $libraryPath = [System.IO.Path]::Combine($Binaries, [string]$manifest.library)
                if (Test-Path -LiteralPath $libraryPath -PathType Leaf) {
                    Remove-Item -LiteralPath $libraryPath -Force
                }
            }
        }
        catch {
            Write-Warning "Could not parse fixture manifest for cleanup: $manifestPath ($($_.Exception.Message))"
        }
        Remove-Item -LiteralPath $manifestPath -Force
    }
}

try {
    foreach ($fixture in $Fixtures) {
        Invoke-StageFixture -ManifestPath $fixture.Manifest
        $Staged.Add($fixture.Name)
    }

    $Exec = "Automation RunTests $Filter;quit"
    & $Editor $Project "-ExecCmds=$Exec" -unattended -nullrhi -nosplash -log "-abslog=$LogPath" | Out-Null
    $ExitCode = $LASTEXITCODE

    $Text = if (Test-Path -LiteralPath $LogPath -PathType Leaf) {
        Get-Content -LiteralPath $LogPath -Raw
    } else { '' }
    $Success = ([regex]::Matches($Text, 'Test Completed\. Result=\{Success\}')).Count
    $Fail = ([regex]::Matches($Text, 'Test Completed\. Result=\{Fail\}')).Count
    Write-Output ("{0} | success={1} fail={2} exit={3} log={4}" -f $Filter, $Success, $Fail, $ExitCode, $LogPath)
    if ($Fail -gt 0 -or $ExitCode -ne 0) {
        exit 1
    }
}
finally {
    if (-not $KeepFixtures) {
        foreach ($name in $Staged) {
            Remove-StagedFixture -ModuleName $name
        }
    }
}
