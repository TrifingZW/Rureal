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
$BindingsWorkspace = [System.IO.Path]::Combine($ProjectDir, 'Intermediate', 'Rureal', 'Bindings')
$Staged = [System.Collections.Generic.List[string]]::new()

function Get-Sha256Prefixed {
    param([Parameter(Mandatory)][byte[]]$Bytes)
    $digest = [System.Security.Cryptography.SHA256]::HashData($Bytes)
    return 'sha256:' + [System.Convert]::ToHexString($digest).ToLowerInvariant()
}

function Assert-BindingsWorkspacePrepared {
    param(
        [Parameter(Mandatory)][string]$Workspace,
        [Parameter(Mandatory)][string]$TargetName,
        [Parameter(Mandatory)][string]$ConfigurationName
    )
    $indexPath = [System.IO.Path]::Combine($Workspace, 'RurealBindings.json')
    if (-not (Test-Path -LiteralPath $indexPath -PathType Leaf)) {
        throw "Prepared bindings workspace not found: $indexPath; run cargo xtask generate for target $TargetName first."
    }
    $index = [System.IO.File]::ReadAllText($indexPath) | ConvertFrom-Json -AsHashtable
    foreach ($field in 'schemaVersion', 'snapshotHash', 'abiFingerprint', 'identity', 'files') {
        if (-not $index.ContainsKey($field)) {
            throw "Bindings workspace index is missing '$field': $indexPath"
        }
    }
    if ($index['identity'] -isnot [hashtable]) {
        throw "Bindings workspace index has no target identity block: $indexPath"
    }
    $identity = $index['identity']
    $expectedArchitecture = if ($Architecture -eq 'x86_64') { 'x64' } else { $Architecture }
    $expected = @{
        target = $Target
        targetType = 'Editor'
        configuration = $ConfigurationName
        platform = $Platform
        architecture = $expectedArchitecture
    }
    foreach ($field in $expected.Keys) {
        $actual = [string]$identity[$field]
        if (-not [string]::Equals($actual, [string]$expected[$field], [System.StringComparison]::Ordinal)) {
            throw "Bindings workspace target mismatch for ${field}: expected '$($expected[$field])', workspace has '$actual' ($indexPath)"
        }
    }
    $fingerprint = [string]$index['abiFingerprint']
    if ($fingerprint -notmatch '^sha256:[0-9a-f]{64}$') {
        throw "Bindings workspace index has an invalid abiFingerprint '$fingerprint': $indexPath"
    }
    $files = $index['files']
    if ($files -isnot [hashtable] -or -not $files.ContainsKey('bindings/src/abi.rs')) {
        throw "Bindings workspace file manifest does not list bindings/src/abi.rs: $indexPath"
    }
    foreach ($relative in $files.Keys) {
        $path = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($Workspace, [string]$relative))
        if (-not $path.StartsWith(([System.IO.Path]::GetFullPath($Workspace)).TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)) {
            throw "Bindings workspace file manifest path escapes the workspace: $relative"
        }
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            throw "Bindings workspace managed file is missing: $relative"
        }
        $actual = Get-Sha256Prefixed ([System.IO.File]::ReadAllBytes($path))
        $expectedHash = [string]$files[$relative]
        if (-not [string]::Equals($actual, $expectedHash, [System.StringComparison]::OrdinalIgnoreCase)) {
            throw "Bindings workspace managed file digest mismatch for ${relative}: expected $expectedHash, got $actual"
        }
    }
    $abiPath = [System.IO.Path]::Combine($Workspace, 'bindings', 'src', 'abi.rs')
    $abiText = [System.IO.File]::ReadAllText($abiPath)
    if (-not $abiText.Contains('RUREAL_ABI_FINGERPRINT_NUL') -or
        $abiText.Contains('fn rureal_generated_abi_fingerprint') -or $abiText.Contains('no_mangle')) {
        throw "Bindings workspace abi.rs does not match the workspace fingerprint contract: $abiPath"
    }
    $requiredHandwritten = @{
        '/Script/Engine.HitResult' = 'handwritten:Engine:hit_result'
        '/Script/Engine.LatentActionInfo' = 'handwritten:Engine:hit_result'
        '/Script/Engine.ETraceTypeQuery' = 'handwritten:Engine:hit_result'
        '/Script/EnhancedInput.EInputActionValueType' = 'handwritten:EnhancedInput:input'
        '/Script/EnhancedInput.InputActionValue' = 'handwritten:EnhancedInput:input'
        '/Script/CoreUObject.Transform' = 'handwritten:CoreUObject:transform'
    }
    $indexTypes = @($index['types'])
    foreach ($typePath in $requiredHandwritten.Keys) {
        $entry = $indexTypes | Where-Object { $_.path -eq $typePath } | Select-Object -First 1
        if ($null -eq $entry) {
            throw "Bindings workspace index is missing handwritten type '$typePath': $indexPath"
        }
        if ([string]$entry.owner -ne [string]$requiredHandwritten[$typePath]) {
            throw "Bindings workspace type '$typePath' owner mismatch: expected '$($requiredHandwritten[$typePath])', got '$($entry.owner)' ($indexPath)"
        }
        if ($null -ne $entry.file) {
            throw "Bindings workspace type '$typePath' must not generate a duplicate definition file: '$($entry.file)'"
        }
    }
    foreach ($forbidden in @('engine/src/engine/hit_result.rs',
        'engine/src/engine/latent_action_info.rs', 'engine/src/engine/trace_type_query.rs',
        'engine/src/enhanced_input/input_action_value_type.rs',
        'engine/src/enhanced_input/input_action_value.rs',
        'engine/src/core_uobject/transform.rs')) {
        if ($files.ContainsKey($forbidden)) {
            throw "Bindings workspace generated a duplicate handwritten definition file: $forbidden"
        }
    }
    $enginePackage = @($index['packages']) | Where-Object { $_.name -eq 'rureal-engine' } | Select-Object -First 1
    if ($null -ne $enginePackage) {
        $engineLib = [System.IO.Path]::Combine(
            $Workspace, [string]$enginePackage.directory, 'src', 'lib.rs')
        if (Test-Path -LiteralPath $engineLib -PathType Leaf) {
            $engineLibText = [System.IO.File]::ReadAllText($engineLib)
            if (-not ($engineLibText.Contains("#[cfg(test)]`n#[path = ") -or
                $engineLibText.Contains("#[cfg(test)]`r`n#[path = ")) -or
                -not $engineLibText.Contains('mod test_support;')) {
                throw "Bindings workspace test_support must be declared cfg(test) at the crate root: $engineLib"
            }
        }
    }
    return $fingerprint
}

function Invoke-StageFixture {
    param(
        [Parameter(Mandatory)][string]$ManifestPath,
        [Parameter(Mandatory)][string]$ExpectedAbiFingerprint
    )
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
            --architecture $Architecture --ubt-metadata $Metadata --versioned --offline `
            --bindings-workspace $BindingsWorkspace `
            --expected-abi-fingerprint $ExpectedAbiFingerprint @stageOptions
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
                $library = [string]$manifest.library
                if ([System.IO.Path]::GetFileName($library) -ne $library -or
                    $library.IndexOfAny([System.IO.Path]::GetInvalidFileNameChars()) -ge 0) {
                    throw "Unexpected library field '$library'."
                }
                $libraryPath = [System.IO.Path]::Combine($Binaries, $library)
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
    $ExpectedAbiFingerprint = Assert-BindingsWorkspacePrepared `
        -Workspace $BindingsWorkspace -TargetName $Target -ConfigurationName $Configuration
    foreach ($fixture in $Fixtures) {
        Invoke-StageFixture -ManifestPath $fixture.Manifest -ExpectedAbiFingerprint $ExpectedAbiFingerprint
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
    if ($Success -le 0 -or $Fail -gt 0 -or $ExitCode -ne 0) {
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
