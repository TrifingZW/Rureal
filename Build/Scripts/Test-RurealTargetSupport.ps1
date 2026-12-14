#Requires -Version 7.0
<#
.SYNOPSIS
    Non-building M5-05 precheck for Rureal target, platform and architecture
    combinations.
.DESCRIPTION
    Reads the declared matrix from RurealReleaseTargetMatrix.ps1 and checks the
    local host, engine installation, project target definitions and the declared
    status for every requested combination. It never builds, cooks, packages,
    launches a game or invokes Cargo/UBT/UAT.

    The precheck can report Ready when the preconditions are present, but it
    never reports Passed. Passed is reserved for collected build, Cook/Package
    and cold-start evidence. NotRun and Unsupported always stay NotRun and
    Unsupported here.

    Use -DeclarationOnly to print or write the declared matrix without a project
    or engine. Use -OutputDirectory to write target-support.json; the directory
    must not already exist.
.PARAMETER Project
    Optional .uproject path. When supplied, the precheck inspects Source/*.Target.cs
    to confirm the requested target definitions exist.
.PARAMETER EngineRoot
    Optional Engine directory containing Build/Build.version. When supplied, the
    precheck checks the engine platform directory.
.PARAMETER Platform
    Requested UE platform: Win64, Mac, Linux or LinuxArm64. Defaults to Win64.
.PARAMETER Architecture
    Requested architecture: x86_64 or arm64. Defaults to x86_64.
.PARAMETER TargetTypes
    Target types to precheck. Defaults to Editor, Game, Client and Server.
.PARAMETER Configurations
    Configurations to precheck. Defaults to Development and Shipping.
.PARAMETER DeclarationOnly
    Write or print the declared matrix and skip all environment checks.
.PARAMETER FailOnBlocked
    Exit unsuccessfully when any requested row is Blocked.
#>
[CmdletBinding()]
param(
    [string] $Project,
    [string] $EngineRoot,
    [string] $Platform = 'Win64',
    [string] $Architecture = 'x86_64',
    [ValidateSet('Editor', 'Game', 'Client', 'Server', 'UncookedOnly')] [string[]] $TargetTypes = @('Editor', 'Game', 'Client', 'Server'),
    [ValidateSet('Development', 'Shipping')] [string[]] $Configurations = @('Development', 'Shipping'),
    [string] $OutputDirectory,
    [switch] $DeclarationOnly,
    [switch] $FailOnBlocked
)

$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')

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

function Get-HostIdentity {
    $Info = Get-RurealReleaseHost
    $Info.nativePlatform = $Platform -eq $Info.targetPlatform
    $Info.nativeArchitecture = $Architecture -eq $Info.architecture
    return $Info
}

function Get-EnginePlatformDirectoryName([string] $TargetPlatform) {
    switch ($TargetPlatform) {
        'Win64' { return 'Windows' }
        'Mac' { return 'Mac' }
        'Linux' { return 'Linux' }
        'LinuxArm64' { return 'Linux' }
        default { return $TargetPlatform }
    }
}

function Get-ObservedTargets([string] $ProjectPath) {
    $ProjectDirectory = Split-Path -Parent $ProjectPath
    $SourceDirectory = Join-Path $ProjectDirectory 'Source'
    if (-not (Test-Path -LiteralPath $SourceDirectory -PathType Container)) {
        return @()
    }
    $Targets = @()
    foreach ($File in @(Get-ChildItem -LiteralPath $SourceDirectory -File -Filter '*.Target.cs')) {
        $Targets += Get-RurealTargetDefinition $File
    }
    return @($Targets)
}


function New-Check([string] $Name, [bool] $Passed, [string] $Detail) {
    [ordered] @{
        name = $Name
        passed = $Passed
        detail = $Detail
    }
}

function Copy-TargetMatrixRows {
    param([object[]] $Rows)
    @(foreach ($Row in $Rows) {
        $Copy = [ordered]@{}
        foreach ($Name in $Row.Keys) { $Copy[$Name] = $Row[$Name] }
        $Copy
    })
}

function Assert-TargetMatrixRejects {
    param([string] $Fixture, [string] $Reason, [object[]] $Rows)
    try {
        $null = Assert-RurealReleaseTargetMatrix -Matrix $Rows
    } catch {
        if ($_.Exception.Message -notmatch $Reason) { throw }
        return
    }
    throw "Synthetic target matrix fixture was accepted: $Fixture"
}

function Assert-TargetDeclarationFixtures {
    <# Synthetic positive and negative declarations. No UE, Cargo or file access. #>
    param([object[]] $Matrix)
    $Positive = Copy-TargetMatrixRows $Matrix
    $null = Assert-RurealReleaseTargetMatrix -Matrix $Positive
    foreach ($Required in @(
        'Win64|x86_64|Server|Shipping'
        'Win64|arm64|Client|Development'
        'Mac|arm64|Client|Development'
        'Linux|x86_64|Server|Shipping'
        'LinuxArm64|arm64|Client|Development'
        'LinuxArm64|arm64|Server|Shipping'
        'LinuxArm64|arm64|Editor|Shipping')) {
        if (@($Positive | Where-Object { $_.key -ceq $Required }).Count -ne 1) {
            throw "Synthetic target matrix fixture is missing $Required"
        }
    }

    $Rows = Copy-TargetMatrixRows $Matrix
    $Claim = @($Rows | Where-Object { $_.key -ceq 'Win64|x86_64|Server|Development' })[0]
    $Claim.status = 'Passed'; $Claim.build = 'Passed'; $Claim.cookPackage = 'Passed'; $Claim.coldStart = 'Passed'
    $Claim.evidence = 'fixture'; $Claim.certification = 'Certified: fixture'
    Assert-TargetMatrixRejects 'server borrows the Game certification' 'not backed by the certified' $Rows

    $Rows = Copy-TargetMatrixRows $Matrix
    $Disguised = @($Rows | Where-Object { $_.key -ceq 'LinuxArm64|arm64|Client|Development' })[0]
    $Disguised.platform = 'Linux'; $Disguised.key = 'Linux|arm64|Client|Development'
    Assert-TargetMatrixRejects 'LinuxArm64 written as Linux/arm64' 'Undeclared or mismatched target triple' $Rows

    $Rows = Copy-TargetMatrixRows $Matrix
    $Runtime = @($Rows | Where-Object { $_.key -ceq 'Mac|arm64|Client|Shipping' })[0]
    $Runtime.runtimeRelative = 'Binaries/Rust/Mac'
    Assert-TargetMatrixRejects 'Mac arm64 runtime without the arm64 folder' 'Unexpected runtime directory' $Rows

    $Rows = Copy-TargetMatrixRows $Matrix
    $Prefix = @($Rows | Where-Object { $_.key -ceq 'Linux|x86_64|Game|Development' })[0]
    $Prefix.libraryPrefix = ''
    Assert-TargetMatrixRejects 'Linux library without the lib prefix' 'Unexpected library identity' $Rows

    $Rows = Copy-TargetMatrixRows $Matrix
    $Arch = @($Rows | Where-Object { $_.key -ceq 'Win64|arm64|Server|Development' })[0]
    $Arch.ueArchitecture = 'x64'
    Assert-TargetMatrixRejects 'Win64 arm64 row with an x64 UBT architecture' 'Unexpected UBT architecture' $Rows

    $Rows = Copy-TargetMatrixRows $Matrix
    $Archive = @($Rows | Where-Object { $_.key -ceq 'Linux|x86_64|Server|Shipping' })[0]
    $Archive.archiveName = 'Linux'
    Assert-TargetMatrixRejects 'Server archive without the role suffix' 'Unexpected archive name' $Rows

    $Rows = Copy-TargetMatrixRows $Matrix
    $Unsupported = @($Rows | Where-Object { $_.key -ceq 'Win64|x86_64|Game|Development' })[0]
    $Unsupported.status = 'Unsupported'; $Unsupported.build = 'Unsupported'
    $Unsupported.cookPackage = 'Unsupported'; $Unsupported.coldStart = 'Unsupported'
    Assert-TargetMatrixRejects 'Game row declared Unsupported' 'Unsupported row is not an engine-distribution limitation' $Rows

    $Rows = Copy-TargetMatrixRows $Matrix
    $Kind = @($Rows | Where-Object { $_.key -ceq 'LinuxArm64|arm64|Server|Shipping' })[0]
    $Kind.coldStartKind = 'PackagedClient'
    Assert-TargetMatrixRejects 'dedicated server labelled as a client cold start' 'Unexpected cold-start kind' $Rows

    $Rows = Copy-TargetMatrixRows $Matrix
    $Rows += Copy-TargetMatrixRows @($Matrix | Where-Object { $_.key -ceq 'Mac|arm64|Client|Shipping' })
    Assert-TargetMatrixRejects 'duplicate Mac Client row' 'Duplicate or malformed target matrix key' $Rows

    return $true
}

$Matrix = @(Get-RurealReleaseTargetMatrix)
$null = Assert-RurealReleaseTargetMatrix -Matrix $Matrix
$null = Assert-TargetDeclarationFixtures -Matrix $Matrix
$ModuleMatrix = @(Get-RurealReleaseModuleMatrix)
$null = Assert-RurealReleaseModuleMatrix -Matrix $ModuleMatrix
$VersionMatrix = @(Get-RurealReleaseEngineVersionMatrix)
$null = Assert-RurealReleaseEngineVersionMatrix -Matrix $VersionMatrix
$HostIdentity = if (-not $DeclarationOnly) { Get-HostIdentity } else { $null }

$ProjectName = $null
$ObservedTargets = @()
$EnginePlatformCheck = $null
if (-not $DeclarationOnly) {
    if (-not [string]::IsNullOrWhiteSpace($Project)) {
        $Project = Resolve-FileSystemPath $Project
        if (-not (Test-Path -LiteralPath $Project -PathType Leaf)) {
            throw "Project file not found: $Project"
        }
        $ProjectName = [IO.Path]::GetFileNameWithoutExtension($Project)
        $ObservedTargets = @(Get-ObservedTargets $Project)
    }
    if (-not [string]::IsNullOrWhiteSpace($EngineRoot)) {
        $EngineRoot = Resolve-FileSystemPath $EngineRoot
        $EnginePlatformName = Get-EnginePlatformDirectoryName $Platform
        $PlatformDirectory = Join-Path $EngineRoot "Platforms/$EnginePlatformName"
        $RuntimeDirectory = Join-Path $EngineRoot "Source/Runtime/$EnginePlatformName"
        $UbtDirectory = Join-Path $EngineRoot "Source/Programs/UnrealBuildTool/Platform/$EnginePlatformName"
        $VersionPath = Join-Path $EngineRoot 'Build/Build.version'
        $Version = if (Test-Path -LiteralPath $VersionPath -PathType Leaf) {
            Get-Content -LiteralPath $VersionPath -Raw | ConvertFrom-Json
        } else { $null }
        $EnginePlatformCheck = [ordered] @{
            name = $EnginePlatformName
            path = $PlatformDirectory
            exists = (Test-Path -LiteralPath $PlatformDirectory -PathType Container) -or
                (Test-Path -LiteralPath $RuntimeDirectory -PathType Container) -or
                (Test-Path -LiteralPath $UbtDirectory -PathType Container)
            ue58 = $Version.MajorVersion -eq 5 -and $Version.MinorVersion -eq 8
            build = Test-Path -LiteralPath (Join-Path $EngineRoot $HostIdentity.build) -PathType Leaf
            uat = Test-Path -LiteralPath (Join-Path $EngineRoot $HostIdentity.uat) -PathType Leaf
        }
    }
}

$Rows = @()
if ($DeclarationOnly) {
    $Rows = @($Matrix)
} else {
    $Rows = @(
        foreach ($TargetType in @($TargetTypes | Where-Object { $_ -ne 'UncookedOnly' })) {
            foreach ($Configuration in $Configurations) {
                $Declared = Find-RurealTargetMatrixRow -Matrix $Matrix -Platform $Platform `
                    -Architecture $Architecture -TargetType $TargetType -Configuration $Configuration
                $Checks = [Collections.Generic.List[object]]::new()

                if ($Declared) {
                    $Checks.Add((New-Check 'declared' $true "Declared status is $($Declared.status)."))
                } else {
                    $Checks.Add((New-Check 'declared' $false 'Combination is not in the declared matrix.'))
                }

                if ($TargetType -eq 'Editor' -and $Configuration -eq 'Shipping') {
                    $Checks.Add((New-Check 'editorShipping' $false 'Unreal Engine does not support Editor Shipping.'))
                } else {
                    $Checks.Add((New-Check 'editorShipping' $true 'Configuration is supported by the target type.'))
                }

                if ($null -ne $EnginePlatformCheck) {
                    $Checks.Add((New-Check 'enginePlatform' $EnginePlatformCheck.exists `
                        "Engine platform '$($EnginePlatformCheck.name)' at $($EnginePlatformCheck.path)."))
                } else {
                    $Checks.Add((New-Check 'enginePlatform' $false 'No EngineRoot supplied; engine platform was not inspected.'))
                }

                if ($EnginePlatformCheck) {
                    $Checks.Add((New-Check 'engineVersion' $EnginePlatformCheck.ue58 'Requires UE 5.8 Build.version.'))
                    $Checks.Add((New-Check 'buildLauncher' $EnginePlatformCheck.build "Expected $($HostIdentity.build)."))
                    if ($TargetType -ne 'Editor') {
                        $Checks.Add((New-Check 'uatLauncher' $EnginePlatformCheck.uat "Expected $($HostIdentity.uat)."))
                    }
                }
                $Checks.Add((New-Check 'hostPlatform' $HostIdentity.nativePlatform `
                    "Host platform is $($HostIdentity.platform); requested $Platform."))
                $Checks.Add((New-Check 'hostArchitecture' $HostIdentity.nativeArchitecture `
                    "Host architecture is $($HostIdentity.architecture); requested $Architecture."))

                if ($ProjectName) {
                    $Root = Split-Path -Parent $Project
                    foreach ($Relative in @('Rust/Cargo.toml', 'Plugins/Rureal/Rureal.uplugin', 'Plugins/Rureal/Rust/Cargo.toml')) {
                        $Checks.Add((New-Check 'projectInput' (Test-Path -LiteralPath (Join-Path $Root $Relative) -PathType Leaf) "Expected $Relative."))
                    }
                    $ExpectedName = if ($TargetType -eq 'Game') { $ProjectName } else { "$ProjectName$TargetType" }
                    $CandidateTargets = @($ObservedTargets | Where-Object {
                        [string] $_.name -eq $ExpectedName -or
                        [string] $_.targetType -eq $TargetType
                    })
                    $Exact = @($CandidateTargets | Where-Object { $_.name -ceq $ExpectedName -and $_.targetType -eq $TargetType })
                    if ($Exact.Count -eq 1) {
                        $Checks.Add((New-Check 'targetDefinition' $true "Found $($Exact[0].file)."))
                    } elseif ($CandidateTargets.Count -gt 0) {
                        $Names = @($CandidateTargets | ForEach-Object { $_.name }) -join ', '
                        $Checks.Add((New-Check 'targetDefinition' $false `
                            "Expected '$ExpectedName.Target.cs' declaring TargetType.$TargetType; candidates: $Names."))
                    } else {
                        $Checks.Add((New-Check 'targetDefinition' $false `
                            "No '$ExpectedName.Target.cs' or other $TargetType target was found."))
                    }
                } else {
                    $Checks.Add((New-Check 'targetDefinition' $false 'No Project supplied; target definitions were not inspected.'))
                }

                $PrecheckStatus = 'Ready'
                $Reason = 'Preconditions are present; this is not Passed and no build evidence exists yet.'
                if (-not $Declared) {
                    $PrecheckStatus = 'Blocked'
                    $Reason = 'Combination is not in the declared matrix.'
                } elseif ($Declared.status -in @('Unsupported', 'OutOfScope')) {
                    $PrecheckStatus = $Declared.status
                    $Reason = [string] $Declared.reason
                } else {
                    $Failures = @($Checks | Where-Object { -not $_.passed })
                    if ($Failures.Count -gt 0) {
                        $PrecheckStatus = 'Blocked'
                        $Reason = ($Failures | ForEach-Object { $_.detail }) -join ' '
                    } elseif ($Declared.status -eq 'Passed') {
                        # The declared status stays backed by previously collected evidence;
                        # this precheck does not add new evidence.
                        $Reason = 'Certified row is precheck-ready on the native host; rerun the evidence pipeline to produce fresh evidence.'
                    }
                }

                [ordered] @{
                    platform = $Platform
                    architecture = $Architecture
                    targetType = $TargetType
                    configuration = $Configuration
                    ueArchitecture = $Declared.ueArchitecture
                    targetTriple = $Declared.targetTriple
                    runtimeRelative = $Declared.runtimeRelative
                    archiveName = $Declared.archiveName
                    cookPackage = if ($Declared) { $Declared.cookPackage } else { $null }
                    cookPackageReason = if ($Declared) { $Declared.cookPackageReason } else { $null }
                    coldStart = if ($Declared) { $Declared.coldStart } else { $null }
                    coldStartKind = if ($Declared) { $Declared.coldStartKind } else { $null }
                    coldStartReason = if ($Declared) { $Declared.coldStartReason } else { $null }
                    declaredStatus = if ($Declared) { $Declared.status } else { $null }
                    declaredReason = if ($Declared) { $Declared.reason } else { $null }
                    certification = if ($Declared) { $Declared.certification } else { $null }
                    precheckStatus = $PrecheckStatus
                    runnable = $PrecheckStatus -eq 'Ready'
                    reason = $Reason
                    checks = @($Checks)
                }
            }
        }
    )
}

if (-not $DeclarationOnly -and $TargetTypes -contains 'UncookedOnly') {
    $PluginRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
    $Uplugin = Join-Path $PluginRoot 'Rureal.uplugin'
    $ModuleDeclared = $false
    $ModuleDetail = "Plugin descriptor not found: $Uplugin"
    if (Test-Path -LiteralPath $Uplugin -PathType Leaf) {
        try {
            $PluginJson = Get-Content -LiteralPath $Uplugin -Raw | ConvertFrom-Json
            $Found = @($PluginJson.Modules | Where-Object {
                $_.Type -ceq 'UncookedOnly' -and $_.Name -ceq 'RurealAsyncBlueprint'
            })
            $ModuleDeclared = $Found.Count -eq 1
            $ModuleDetail = if ($ModuleDeclared) {
                'RurealAsyncBlueprint is declared as UncookedOnly.'
            } else {
                'Expected exactly one UncookedOnly module named RurealAsyncBlueprint.'
            }
        } catch {
            $ModuleDetail = "Could not parse $Uplugin : $($_.Exception.Message)"
        }
    }
    $DeclaredModule = @($ModuleMatrix | Where-Object { $_.moduleType -eq 'UncookedOnly' })
    foreach ($Configuration in $Configurations) {
        $Checks = [Collections.Generic.List[object]]::new()
        $Checks.Add((New-Check 'declared' ($DeclaredModule.Count -eq 1) 'UncookedOnly is a declared module kind, not a target.'))
        $Checks.Add((New-Check 'moduleDeclaration' $ModuleDeclared $ModuleDetail))
        if ($EnginePlatformCheck) {
            $Checks.Add((New-Check 'engineVersion' $EnginePlatformCheck.ue58 'Requires UE 5.8 Build.version.'))
        }
        $Checks.Add((New-Check 'targetType' $false 'UncookedOnly is not a UE TargetType and has no build, Cook/Package or cold-start action.'))
        $Rows += [ordered] @{
            platform = $Platform
            architecture = $Architecture
            targetType = 'UncookedOnly'
            configuration = $Configuration
            moduleType = 'UncookedOnly'
            modules = if ($DeclaredModule.Count -eq 1) { @($DeclaredModule[0].modules) } else { @() }
            ueArchitecture = $null
            targetTriple = $null
            runtimeRelative = $null
            archiveName = $null
            declaredStatus = if ($DeclaredModule.Count -eq 1) { $DeclaredModule[0].status } else { $null }
            declaredReason = if ($DeclaredModule.Count -eq 1) { $DeclaredModule[0].reason } else { $null }
            certification = if ($DeclaredModule.Count -eq 1) { $DeclaredModule[0].certification } else { $null }
            precheckStatus = 'Blocked'
            runnable = $false
            reason = 'UncookedOnly is a module kind, not a UBT target type; use target rows for build evidence.'
            checks = @($Checks)
        }
    }
}

$Report = [ordered] @{
    schemaVersion = 1
    kind = 'rurealTargetSupportPrecheck'
    generatedAtUtc = [DateTime]::UtcNow.ToString('o')
    declarationOnly = [bool] $DeclarationOnly
    project = $Project
    engineRoot = $EngineRoot
    enginePlatform = $EnginePlatformCheck
    host = $HostIdentity
    certified = [ordered] @{
        engineVersion = $script:RurealCertifiedEngineVersion
        platform = $script:RurealCertifiedPlatform
        architecture = $script:RurealCertifiedArchitecture
    }
    requested = [ordered] @{
        platform = $Platform
        architecture = $Architecture
        targetTypes = @($TargetTypes)
        configurations = @($Configurations)
    }
    rows = @($Rows)
    matrix = @($Matrix)
    moduleKinds = @($ModuleMatrix)
    engineVersions = @($VersionMatrix)
    note = 'Non-building precheck. Ready means the local preconditions are present. Passed is never produced here: only collected build, Cook/Package and cold-start evidence can pass a row. NotRun, Unsupported and OutOfScope are never promoted. UncookedOnly is a module kind and never becomes a target row.'
}

$Header = 'Platform  Architecture  Target  Configuration  Declared    Precheck     Runnable'
Write-Host $Header
foreach ($Row in $Rows) {
    $DeclaredStatus = if ($Row.Contains('declaredStatus')) { $Row.declaredStatus } else { $Row.status }
    $PrecheckStatus = if ($Row.Contains('precheckStatus')) { $Row.precheckStatus } else { 'Declaration' }
    $Runnable = if ($Row.Contains('runnable')) { $Row.runnable } else { $false }
    Write-Host ('{0,-9} {1,-13} {2,-7} {3,-14} {4,-11} {5,-11} {6}' -f
        $Row.platform, $Row.architecture, $Row.targetType,
        $Row.configuration, $DeclaredStatus, $PrecheckStatus, $Runnable)
}

Write-Host ''
Write-Host 'Module  Modules                                      Phase         Declared    Evidence'
foreach ($Module in $ModuleMatrix) {
    Write-Host ('{0,-7} {1,-44} {2,-13} {3,-11} {4}' -f
        $Module.moduleType, ($Module.modules -join ','), $Module.loadingPhase,
        $Module.status, $(if ($Module.evidence) { $Module.evidence } else { '-' }))
}

Write-Host ''
Write-Host 'UE      Status      Evidence'
foreach ($Version in $VersionMatrix) {
    Write-Host ('{0,-7} {1,-11} {2}' -f
        $Version.version, $Version.status, $(if ($Version.evidence) { $Version.evidence } else { '-' }))
}

if (-not [string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $OutputDirectory = Resolve-FileSystemPath $OutputDirectory
    if (Test-Path -LiteralPath $OutputDirectory) {
        throw "OutputDirectory already exists: $OutputDirectory"
    }
    $null = New-Item -ItemType Directory -Path $OutputDirectory
    $ReportPath = Join-Path $OutputDirectory 'target-support.json'
    $Report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $ReportPath -Encoding utf8
    Write-Host "Target support precheck: $ReportPath"
}

if ($FailOnBlocked) {
    $Blocked = @($Rows | Where-Object { $_.Contains('precheckStatus') -and $_.precheckStatus -eq 'Blocked' })
    if ($Blocked.Count -gt 0) {
        throw "$($Blocked.Count) target combination(s) are Blocked."
    }
}
