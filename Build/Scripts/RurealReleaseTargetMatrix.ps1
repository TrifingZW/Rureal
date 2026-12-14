#Requires -Version 7.0
<#
.SYNOPSIS
    Shared UE 5.8 target identities and reviewed M5-05 evidence, not a test run.
.DESCRIPTION
    Exact single-slice mappings only. A new descriptor, toolchain, host or target
    file is not evidence. Never copy a historical Passed into an unexecuted row.
#>
$script:RurealCertifiedEngineVersion = '5.8'
$script:RurealCertifiedPlatform = 'Win64'
$script:RurealCertifiedArchitecture = 'x86_64'
$script:RurealPassedEvidence = 'D:/Evidence/RurealM505Final3/release-pipeline-evidence.json'

function Get-RurealReleaseTargetMatrix {
    [CmdletBinding()]
    param(
        [ValidateSet('5.8')] [string] $CertifiedEngineVersion = $script:RurealCertifiedEngineVersion,
        [ValidateNotNullOrEmpty()] [string] $PassedEvidence = $script:RurealPassedEvidence
    )
    # LinuxArm64 is a UE platform, not -Platform=Linux -Architecture=arm64.
    $Pairs = @(
        @{ platform = 'Win64';      arch = 'x86_64'; triple = 'x86_64-pc-windows-msvc' }
        @{ platform = 'Win64';      arch = 'arm64';  triple = 'aarch64-pc-windows-msvc' }
        @{ platform = 'Mac';        arch = 'x86_64'; triple = 'x86_64-apple-darwin' }
        @{ platform = 'Mac';        arch = 'arm64';  triple = 'aarch64-apple-darwin' }
        @{ platform = 'Linux';      arch = 'x86_64'; triple = 'x86_64-unknown-linux-gnu' }
        @{ platform = 'LinuxArm64'; arch = 'arm64';  triple = 'aarch64-unknown-linux-gnu' }
    )
    foreach ($Pair in $Pairs) {
        $Platform = $Pair.platform
        $Arch = $Pair.arch
        $Runtime = "Binaries/Rust/$Platform"
        if ($Arch -eq 'arm64' -and $Platform -in @('Win64', 'Mac')) { $Runtime += '/arm64' }
        $CookPlatform = if ($Platform -eq 'Win64') { 'Windows' } else { $Platform }
        $LibraryExtension = switch ($Platform) { 'Win64' { 'dll' } 'Mac' { 'dylib' } default { 'so' } }
        foreach ($Type in @('Editor', 'Game', 'Client', 'Server')) {
            $Suffix = if ($Type -eq 'Game') { '' } else { $Type }
            foreach ($Config in @('Development', 'Shipping')) {
                $InScope = $Platform -ceq 'Win64' -and $Arch -eq 'x86_64'
                $Status = 'NotRun'
                $Reason = "No reviewed UE $CertifiedEngineVersion $Platform/$Arch $Type $Config build evidence; the certified Win64/x86_64 Game rows do not cover this combination."
                $Dimension = if ($Platform -ne 'Win64') { 'Platform' }
                    elseif ($Arch -ne 'x86_64') { 'Architecture' } else { 'TargetType' }
                if (-not $InScope) {
                    $Status = 'OutOfScope'
                    $Dimension = 'Scope'
                    $Reason = 'Project supports Windows x64 only; this platform/architecture is out of scope and is not a certification target.'
                } elseif ($Type -eq 'Editor' -and $Config -eq 'Shipping') {
                    $Status = 'Unsupported'
                    $Reason = 'Unreal Engine does not support the Editor Shipping configuration.'
                } elseif ($Type -in @('Client', 'Server')) {
                    $Status = 'Unsupported'
                    $Reason = "Installed UE $CertifiedEngineVersion Win64 distribution does not support $Type targets (UBT: $Type targets are not currently supported from this engine distribution). Evidence: Saved/Logs/AgentBuild${Type}Dev.log."
                } elseif ($Type -in @('Editor', 'Game')) {
                    $Status = 'Passed'
                    $Dimension = 'Certified'
                    $Reason = if ($Type -eq 'Editor') { 'Clean Editor UBT only; no Editor Cook/Package or startup.' }
                        else { 'Clean UBT, Cook/Package and packaged cold start.' }
                }
                # A Server row is a dedicated server, not a client process; Editor is never packaged.
                $ColdStartKind = switch ($Type) { 'Editor' { 'None' } 'Server' { 'DedicatedServer' } default { 'PackagedClient' } }
                $PackagedStep = if (-not $InScope) { 'OutOfScope' }
                    elseif ($Type -eq 'Editor') { 'NotApplicable' }
                    else { $Status }
                $CookPackageReason = if (-not $InScope) {
                    $Reason
                } elseif ($Type -eq 'Editor') {
                    'Editor is not a packaged target; no Cook/Package action applies.'
                } elseif ($Status -eq 'Passed' -or $Status -eq 'Unsupported') {
                    $Reason
                } else {
                    "No reviewed UE $CertifiedEngineVersion $Platform/$Arch $Type $Config Cook/Package evidence; the certified Win64/x86_64 Game rows do not cover $Type."
                }
                $ColdStartReason = if (-not $InScope) {
                    $Reason
                } elseif ($Type -eq 'Editor') {
                    'Editor is not a packaged target; no cold-start action applies.'
                } elseif ($Status -eq 'Passed' -or $Status -eq 'Unsupported') {
                    $Reason
                } elseif ($Type -eq 'Server') {
                    "No reviewed UE $CertifiedEngineVersion $Platform/$Arch Server $Config dedicated-server launch evidence; Game/client startup does not cover a dedicated server."
                } else {
                    "No reviewed UE $CertifiedEngineVersion $Platform/$Arch $Type $Config packaged cold-start evidence; the certified Game rows do not cover $Type."
                }
                [ordered] @{
                    key = "$Platform|$Arch|$Type|$Config"
                    platform = $Platform
                    architecture = $Arch
                    ueArchitecture = if ($Arch -eq 'x86_64') { 'x64' } else { 'arm64' }
                    targetTriple = $Pair.triple
                    targetType = $Type
                    targetSuffix = $Suffix
                    configuration = $Config
                    profile = if ($Config -eq 'Shipping') { 'release' } else { 'debug' }
                    runtimeRelative = $Runtime
                    libraryPrefix = if ($Platform -eq 'Win64') { '' } else { 'lib' }
                    libraryExtension = $LibraryExtension
                    archiveName = if ($Type -ne 'Editor') { "$CookPlatform$Suffix" } else { $null }
                    dimension = $Dimension
                    status = $Status
                    reason = $Reason
                    certification = if ($Status -eq 'Passed') { "Certified: UE $CertifiedEngineVersion $Platform/$Arch $Type $Config. $Reason" } elseif ($Status -eq 'OutOfScope') { 'OutOfScope' } else { 'Uncertified' }
                    evidence = if ($Status -eq 'Passed') { $PassedEvidence } else { $null }
                    build = $Status
                    cookPackage = $PackagedStep
                    cookPackageReason = $CookPackageReason
                    coldStart = $PackagedStep
                    coldStartKind = $ColdStartKind
                    coldStartReason = $ColdStartReason
                }
            }
        }
    }
}

function Get-RurealReleaseModuleMatrix {
    <# Module kinds from Rureal.uplugin. This is a declaration, never a substitute for a target row or build evidence. #>
    [CmdletBinding()]
    param(
        [ValidateSet('5.8')] [string] $CertifiedEngineVersion = $script:RurealCertifiedEngineVersion
    )
    $Modules = @(
        @{
            moduleType = 'Runtime'
            modules = @('Rureal', 'RurealBinds', 'RurealUtilities')
            loadingPhase = 'Default'
            reason = 'Runtime modules are exercised by target builds; no separate module-load receipt is reviewed.'
        }
        @{
            moduleType = 'UncookedOnly'
            modules = @('RurealAsyncBlueprint')
            loadingPhase = 'PostDefault'
            reason = 'UncookedOnly modules load only in uncooked Editor/Game processes and have no packaged artifact contract.'
        }
        @{
            moduleType = 'Editor'
            modules = @('RurealEditor')
            loadingPhase = 'Default'
            reason = 'Editor modules load only in Editor targets; no separate Editor module-load receipt is reviewed.'
        }
    )
    foreach ($Module in $Modules) {
        [ordered] @{
            key = "Module|$($Module.moduleType)"
            moduleType = $Module.moduleType
            modules = @($Module.modules)
            loadingPhase = $Module.loadingPhase
            status = 'NotRun'
            reason = $Module.reason
            certification = 'Uncertified'
            evidence = $null
            build = 'NotRun'
            cookPackage = 'NotRun'
            coldStart = 'NotRun'
            note = 'A module kind is not a UE TargetType. Use target rows for UBT, Cook/Package and cold-start evidence.'
        }
    }
}

function Get-RurealReleaseEngineVersionMatrix {
    <# Only a version with reviewed evidence may be Passed. All other boundaries stay NotRun. #>
    [CmdletBinding()]
    param(
        [ValidateSet('5.8')] [string] $CertifiedEngineVersion = $script:RurealCertifiedEngineVersion,
        [ValidateNotNullOrEmpty()] [string] $PassedEvidence = $script:RurealPassedEvidence
    )
    $Versions = @(
        @{
            version = '5.6'
            reason = 'No reviewed UE 5.6 evidence; regenerate the UHT corpus and reverify ABI, deployment identity and Cook after upgrading.'
        }
        @{
            version = '5.7'
            reason = 'No reviewed UE 5.7 evidence; regenerate the UHT corpus and reverify ABI, deployment identity and Cook after upgrading.'
        }
        @{
            version = $CertifiedEngineVersion
            reason = "Win64/x86_64 Editor Development and Game Development/Shipping UBT, Cook/Package and cold start."
        }
    )
    foreach ($Version in $Versions) {
        $Passed = $Version.version -eq $CertifiedEngineVersion
        [ordered] @{
            key = "UE|$($Version.version)"
            version = $Version.version
            status = if ($Passed) { 'Passed' } else { 'NotRun' }
            reason = $Version.reason
            certification = if ($Passed) { "Certified: UE $($Version.version) Win64/x86_64." } else { 'Uncertified' }
            evidence = if ($Passed) { $PassedEvidence } else { $null }
            build = if ($Passed) { 'Passed' } else { 'NotRun' }
            cookPackage = if ($Passed) { 'Passed' } else { 'NotRun' }
            coldStart = if ($Passed) { 'Passed' } else { 'NotRun' }
        }
    }
}

function Assert-RurealReleaseTargetMatrix {
    <# Negative-check the declaration itself. A malformed or over-claimed matrix must not be published as a fixture baseline. #>
    [CmdletBinding()]
    param([object[]] $Matrix = @(Get-RurealReleaseTargetMatrix))
    $Triples = @{
        'Win64|x86_64' = 'x86_64-pc-windows-msvc'
        'Win64|arm64' = 'aarch64-pc-windows-msvc'
        'Mac|x86_64' = 'x86_64-apple-darwin'
        'Mac|arm64' = 'aarch64-apple-darwin'
        'Linux|x86_64' = 'x86_64-unknown-linux-gnu'
        'LinuxArm64|arm64' = 'aarch64-unknown-linux-gnu'
    }
    $Seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($Row in $Matrix) {
        $Key = [string] $Row.key
        $ExpectedKey = "$($Row.platform)|$($Row.architecture)|$($Row.targetType)|$($Row.configuration)"
        if ($Key -cne $ExpectedKey -or -not $Seen.Add($Key)) {
            throw "Duplicate or malformed target matrix key: $Key"
        }
        $Pair = "$($Row.platform)|$($Row.architecture)"
        if (-not $Triples.ContainsKey($Pair) -or $Row.targetTriple -cne $Triples[$Pair]) {
            throw "Undeclared or mismatched target triple in $Key"
        }
        $ExpectedRuntime = "Binaries/Rust/$($Row.platform)"
        if ($Row.architecture -eq 'arm64' -and $Row.platform -in @('Win64', 'Mac')) {
            $ExpectedRuntime += '/arm64'
        }
        if ($Row.runtimeRelative -cne $ExpectedRuntime) {
            throw "Unexpected runtime directory in $Key : $($Row.runtimeRelative)"
        }
        $ExpectedPrefix = if ($Row.platform -eq 'Win64') { '' } else { 'lib' }
        $ExpectedExtension = switch ($Row.platform) { 'Win64' { 'dll' } 'Mac' { 'dylib' } default { 'so' } }
        if ($Row.libraryPrefix -cne $ExpectedPrefix -or $Row.libraryExtension -cne $ExpectedExtension) {
            throw "Unexpected library identity in $Key"
        }
        $ExpectedProfile = if ($Row.configuration -eq 'Shipping') { 'release' } else { 'debug' }
        if ($Row.profile -cne $ExpectedProfile) {
            throw "Unexpected Cargo profile in $Key"
        }
        $ExpectedUeArchitecture = if ($Row.architecture -eq 'x86_64') { 'x64' } else { 'arm64' }
        if ($Row.ueArchitecture -cne $ExpectedUeArchitecture) {
            throw "Unexpected UBT architecture in $Key"
        }
        $ExpectedSuffix = if ($Row.targetType -eq 'Game') { '' } else { $Row.targetType }
        if ($Row.targetSuffix -cne $ExpectedSuffix) {
            throw "Unexpected target suffix in $Key"
        }
        $CookPlatform = if ($Row.platform -eq 'Win64') { 'Windows' } else { $Row.platform }
        $ExpectedArchive = if ($Row.targetType -eq 'Editor') { $null } else { "$CookPlatform$ExpectedSuffix" }
        if ($Row.archiveName -cne $ExpectedArchive) {
            throw "Unexpected archive name in $Key"
        }
        $ExpectedColdStartKind = switch ($Row.targetType) { 'Editor' { 'None' } 'Server' { 'DedicatedServer' } default { 'PackagedClient' } }
        if ($Row.coldStartKind -cne $ExpectedColdStartKind) {
            throw "Unexpected cold-start kind in $Key"
        }
        if ([string]::IsNullOrWhiteSpace([string] $Row.cookPackageReason) -or
            [string]::IsNullOrWhiteSpace([string] $Row.coldStartReason)) {
            throw "Missing per-step reason in $Key"
        }
        $ExpectedCook = if ($Row.platform -ne $script:RurealCertifiedPlatform -or
            $Row.architecture -ne $script:RurealCertifiedArchitecture) { 'OutOfScope' }
            elseif ($Row.targetType -eq 'Editor') { 'NotApplicable' }
            else { $Row.status }
        if ($Row.status -eq 'Passed') {
            if ($Row.platform -ne $script:RurealCertifiedPlatform -or
                $Row.architecture -ne $script:RurealCertifiedArchitecture -or
                $Row.targetType -notin @('Editor', 'Game') -or
                [string]::IsNullOrWhiteSpace([string] $Row.evidence) -or
                $Row.certification -notlike 'Certified:*') {
                throw "Passed row is not backed by the certified Win64/x86_64 declaration: $Key"
            }
        } elseif ($Row.status -eq 'Unsupported') {
            $AllowedUnsupported = $Row.platform -eq $script:RurealCertifiedPlatform -and
                $Row.architecture -eq $script:RurealCertifiedArchitecture -and
                (($Row.targetType -eq 'Editor' -and $Row.configuration -eq 'Shipping') -or
                 $Row.targetType -in @('Client', 'Server'))
            if (-not $AllowedUnsupported -or $null -ne $Row.evidence) {
                throw "Unsupported row is not an engine-distribution limitation: $Key"
            }
        } elseif ($Row.status -eq 'OutOfScope') {
            if (($Row.platform -eq $script:RurealCertifiedPlatform -and
                 $Row.architecture -eq $script:RurealCertifiedArchitecture) -or $null -ne $Row.evidence) {
                throw "OutOfScope row overlaps the certified target or carries evidence: $Key"
            }
        } elseif ($Row.status -ne 'NotRun') {
            throw "Unknown target matrix status in $Key : $($Row.status)"
        }
        if ($Row.status -ne 'Passed' -and $null -ne $Row.evidence) {
            throw "Uncertified row carries evidence: $Key"
        }
        if ($Row.build -cne $Row.status -or $Row.cookPackage -cne $ExpectedCook -or $Row.coldStart -cne $ExpectedCook) {
            throw "Inconsistent per-step status in $Key"
        }
    }
    return $true
}

function Assert-RurealReleaseEngineVersionMatrix {
    [CmdletBinding()]
    param([object[]] $Matrix = @(Get-RurealReleaseEngineVersionMatrix))
    $Seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($Row in $Matrix) {
        if ([string]::IsNullOrWhiteSpace($Row.version) -or -not $Seen.Add([string] $Row.version)) {
            throw "Duplicate or missing engine version: $($Row.version)"
        }
        if ($Row.status -eq 'Passed') {
            if ($Row.version -cne $script:RurealCertifiedEngineVersion -or
                [string]::IsNullOrWhiteSpace([string] $Row.evidence)) {
                throw "Engine version Passed without certified evidence: $($Row.version)"
            }
        } elseif ($Row.status -ne 'NotRun' -or $null -ne $Row.evidence) {
            throw "Unexpected engine version declaration: $($Row.version)"
        }
    }
    return $true
}

function Assert-RurealReleaseModuleMatrix {
    [CmdletBinding()]
    param([object[]] $Matrix = @(Get-RurealReleaseModuleMatrix))
    $Seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($Row in $Matrix) {
        if ($Row.moduleType -notin @('Runtime', 'UncookedOnly', 'Editor') -or
            -not $Seen.Add([string] $Row.moduleType)) {
            throw "Duplicate or unexpected module kind: $($Row.moduleType)"
        }
        if ($Row.status -ne 'NotRun' -or $null -ne $Row.evidence -or
            @($Row.modules).Count -eq 0) {
            throw "Module kind must stay NotRun with declared modules: $($Row.moduleType)"
        }
    }
    if (-not ($Matrix | Where-Object { $_.moduleType -eq 'UncookedOnly' })) {
        throw 'The module matrix must declare UncookedOnly.'
    }
    return $true
}

function Find-RurealTargetMatrixRow {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)] [object[]] $Matrix,
        [Parameter(Mandatory)] [string] $Platform,
        [Parameter(Mandatory)] [string] $Architecture,
        [Parameter(Mandatory)] [string] $TargetType,
        [Parameter(Mandatory)] [string] $Configuration
    )
    $Key = "$Platform|$Architecture|$TargetType|$Configuration"
    $Found = @($Matrix | Where-Object { $_.key -eq $Key })
    if ($Found.Count -eq 1) { return $Found[0] }
    return $null
}

function Get-RurealReleaseTarget {
    <# Resolve paths from trusted inputs, never from an evidence report. #>
    param(
        [string] $ProjectName, [string] $Platform, [string] $Architecture,
        [string] $TargetType, [string] $Configuration, [string] $Module
    )
    if ($ProjectName -cnotmatch '\A[A-Za-z_][A-Za-z0-9_]*\z' -or $Module -cnotmatch '\A[A-Za-z_][A-Za-z0-9_-]*\z') {
        throw 'Expected a conventional UE project name and a Cargo package identifier.'
    }
    $Row = Find-RurealTargetMatrixRow @(Get-RurealReleaseTargetMatrix) $Platform $Architecture $TargetType $Configuration
    if (-not $Row) { throw "Undeclared target: $Platform/$Architecture $TargetType $Configuration" }
    $Row.target = "$ProjectName$($Row.targetSuffix)"
    $Row.projectName = $ProjectName
    $Row.module = $Module
    $Row.manifestName = "$Module.$($Row.configuration).$($Row.targetType).RurealLoad.json"
    $Row.libraryStem = $Row.libraryPrefix + $Module.Replace('-', '_')
    # UE 5.8 appends architecture without a separator on non-x64 Windows.
    $ArchSuffix = if ($Row.platform -eq 'Win64' -and $Row.ueArchitecture -ne 'x64') { $Row.ueArchitecture } else { '' }
    $Decorated = "$($Row.target)-$($Row.platform)-$($Row.configuration)"
    $ReceiptBase = if ($Row.configuration -eq 'Development' -and -not $ArchSuffix) { $Row.target } else { $Decorated }
    $Row.receiptName = "$ReceiptBase$ArchSuffix.target"
    $BinaryBase = if ($Row.configuration -eq 'Development') { $Row.target } else { $Decorated }
    $Row.binaryName = "$BinaryBase$ArchSuffix"
    if ($Row.platform -eq 'Win64') { $Row.binaryName += '.exe' }
    return $Row
}

function Get-RurealReleaseHost {
    <# This describes the PowerShell process which can inspect a native launch, not the requested target. #>
    $Platform = if ($IsWindows) { 'Win64' } elseif ($IsMacOS) { 'Mac' } elseif ($IsLinux) { 'Linux' } else { 'Unknown' }
    $Arch = switch ([Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture) {
        'X64' { 'x86_64' }
        'Arm64' { 'arm64' }
        default { 'unknown' }
    }
    $Build = switch ($Platform) {
        'Win64' { 'Build.bat' }
        'Mac' { 'Mac/Build.sh' }
        'Linux' { 'Linux/Build.sh' }
        default { 'unsupported' }
    }
    return [ordered] @{
        platform = $Platform
        architecture = $Arch
        targetPlatform = if ($Platform -eq 'Linux' -and $Arch -eq 'arm64') { 'LinuxArm64' } else { $Platform }
        build = "Build/BatchFiles/$Build"
        uat = if ($IsWindows) { 'Build/BatchFiles/RunUAT.bat' } else { 'Build/BatchFiles/RunUAT.sh' }
    }
}

function Get-RurealTargetDefinition {
    <# A conventional filename alone is not a Client/Server definition. This is not a C# compiler. #>
    param([IO.FileInfo] $File)
    $Text = [IO.File]::ReadAllText($File.FullName) -replace '(?s)/\*.*?\*/|(?m)//[^\r\n]*', ''
    $Name = $File.Name -replace '\.Target\.cs$', ''
    $Kind = $null
    if ($Text -cmatch ('\bclass\s+' + [regex]::Escape($Name) + 'Target\s*:\s*TargetRules\b') -and
        $Text -cmatch '\bType\s*=\s*TargetType\.(Editor|Game|Client|Server)\s*;') {
        $Kind = $Matches[1]
    }
    [ordered] @{ name = $Name; targetType = $Kind; file = "Source/$($File.Name)" }
}
