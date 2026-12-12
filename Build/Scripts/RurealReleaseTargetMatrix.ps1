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

function Get-RurealReleaseTargetMatrix {
    [CmdletBinding()]
    param(
        [ValidateSet('5.8')] [string] $CertifiedEngineVersion = $script:RurealCertifiedEngineVersion,
        [ValidateNotNullOrEmpty()] [string] $PassedEvidence = 'D:/Evidence/RurealM505Final3/release-pipeline-evidence.json'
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
                $Status = 'NotRun'
                $Reason = "No reviewed UE $CertifiedEngineVersion evidence for $Platform/$Arch $Type $Config."
                $Dimension = if ($Platform -ne 'Win64') { 'Platform' }
                    elseif ($Arch -ne 'x86_64') { 'Architecture' } else { 'TargetType' }
                if ($Type -eq 'Editor' -and $Config -eq 'Shipping') {
                    $Status = 'Unsupported'
                    $Reason = 'Unreal Engine does not support the Editor Shipping configuration.'
                } elseif ($Platform -eq 'Win64' -and $Arch -eq 'x86_64' -and $Type -in @('Editor', 'Game')) {
                    $Status = 'Passed'
                    $Dimension = 'Certified'
                    $Reason = if ($Type -eq 'Editor') { 'Clean Editor UBT only; no Editor Cook/Package or startup.' }
                        else { 'Clean UBT, Cook/Package and packaged cold start.' }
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
                    certification = if ($Status -eq 'Passed') { "Certified: UE $CertifiedEngineVersion $Platform/$Arch $Type $Config. $Reason" } else { 'Uncertified' }
                    evidence = if ($Status -eq 'Passed') { $PassedEvidence } else { $null }
                    build = $Status
                    cookPackage = if ($Type -eq 'Editor') { 'NotRun' } else { $Status }
                    coldStart = if ($Type -eq 'Editor') { 'NotRun' } else { $Status }
                }
            }
        }
    }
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
