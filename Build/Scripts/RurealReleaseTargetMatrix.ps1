#Requires -Version 7.0
<#
.SYNOPSIS
    Declares the M5-05 Rureal target, platform and architecture certification
    matrix.
.DESCRIPTION
    Dot-source this file to call Get-RurealReleaseTargetMatrix. The matrix is a
    declaration, not build evidence:

    - Passed means the named Win64 / UE 5.8 clean build, Cook/Package and
      packaged cold-start evidence exists. It does not mean every target on the
      same platform passed.
    - Unsupported means Unreal Engine or the current staging path cannot produce
      the combination.
    - NotRun means the combination was never built, cooked, packaged or started.
      NotRun must not be read as a pass.

    Only Win64 / UE 5.8 / x86_64 Editor Development and Game
    Development/Shipping are certified today. Client, Server, Mac, Linux and
    Arm64 are declared NotRun or Unsupported. Update the roadmap only after the
    matching evidence has actually been collected.
#>

$script:RurealCertifiedEngineVersion = '5.8'
$script:RurealCertifiedPlatform = 'Win64'
$script:RurealCertifiedArchitecture = 'x86_64'

function New-RurealTargetMatrixRow {
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)] [string] $Platform,
        [Parameter(Mandatory)] [string] $Architecture,
        [Parameter(Mandatory)] [string] $TargetType,
        [Parameter(Mandatory)] [string] $Configuration,
        [Parameter(Mandatory)] [ValidateSet('Passed', 'NotRun', 'Unsupported')] [string] $Status,
        [Parameter(Mandatory)] [string] $Reason,
        [Parameter(Mandatory)] [string] $Dimension,
        [Parameter(Mandatory)] [string] $Certification,
        [string] $Evidence
    )

    [ordered] @{
        key = "$Platform|$Architecture|$TargetType|$Configuration"
        platform = $Platform
        architecture = $Architecture
        targetType = $TargetType
        configuration = $Configuration
        dimension = $Dimension
        status = $Status
        reason = $Reason
        certification = $Certification
        evidence = $Evidence
    }
}

function Get-RurealReleaseTargetMatrix {
    <#
    .SYNOPSIS
        Returns one row per declared platform / architecture / target /
        configuration combination.
    .PARAMETER CertifiedEngineVersion
        Engine version the Passed rows were certified against. Defaults to 5.8.
    .PARAMETER PassedEvidence
        Free-form description of the evidence that backs the Passed rows.
    #>
    [CmdletBinding()]
    param(
        [string] $CertifiedEngineVersion = $script:RurealCertifiedEngineVersion,
        [string] $PassedEvidence = 'Win64 / UE 5.8 clean UBT build, Cook/Package and packaged cold-start evidence'
    )

    $Rows = [Collections.Generic.List[object]]::new()

    # Certified host/target pair. Editor Shipping is never buildable, so it is
    # Unsupported on every platform rather than NotRun.
    $Certified = "Certified: Win64 / UE $CertifiedEngineVersion / x86_64."
    foreach ($TargetType in @('Editor', 'Game', 'Client', 'Server')) {
        foreach ($Configuration in @('Development', 'Shipping')) {
            if ($TargetType -eq 'Editor' -and $Configuration -eq 'Shipping') {
                $Rows.Add((New-RurealTargetMatrixRow `
                    -Platform 'Win64' -Architecture 'x86_64' -TargetType $TargetType `
                    -Configuration $Configuration -Dimension 'TargetType' -Status 'Unsupported' `
                    -Certification $Certified `
                    -Reason 'Unreal Engine does not support the Editor Shipping configuration.'))
                continue
            }

            $IsCertified = $TargetType -in @('Editor', 'Game')
            if ($IsCertified) {
                $Reason = if ($TargetType -eq 'Editor') {
                    "Certified by the Win64 / UE $CertifiedEngineVersion clean Editor UBT build evidence; Editor Cook/Package and cold start are out of scope."
                } else {
                    "Certified by the $PassedEvidence."
                }
                $Evidence = if ($TargetType -eq 'Editor') {
                    "Win64 / UE $CertifiedEngineVersion clean Editor UBT build evidence"
                } else {
                    $PassedEvidence
                }
                $Rows.Add((New-RurealTargetMatrixRow `
                    -Platform 'Win64' -Architecture 'x86_64' -TargetType $TargetType `
                    -Configuration $Configuration -Dimension 'Certified' -Status 'Passed' `
                    -Certification $Certified -Evidence $Evidence `
                    -Reason $Reason))
            } else {
                $Rows.Add((New-RurealTargetMatrixRow `
                    -Platform 'Win64' -Architecture 'x86_64' -TargetType $TargetType `
                    -Configuration $Configuration -Dimension 'TargetType' -Status 'NotRun' `
                    -Certification $Certified `
                    -Reason "$TargetType was not built, cooked, packaged or started. No $TargetType evidence exists yet; add a matching target and collect evidence before claiming Passed."))
            }
        }
    }

    # Cross-platform and cross-architecture rows. Only the native x86_64 Win64
    # pair is certified, so every other pair stays NotRun (or Unsupported for the
    # impossible Editor Shipping combination).
    foreach ($Pair in @(
        @{ Platform = 'Win64'; Architecture = 'arm64'; Dimension = 'Architecture' },
        @{ Platform = 'Mac'; Architecture = 'arm64'; Dimension = 'Platform' },
        @{ Platform = 'Linux'; Architecture = 'x86_64'; Dimension = 'Platform' }
    )) {
        $Certification = "Uncertified: no evidence for $($Pair.Platform) / $($Pair.Architecture); only Win64 / UE $CertifiedEngineVersion / x86_64 is certified."
        foreach ($TargetType in @('Editor', 'Game', 'Client', 'Server')) {
            foreach ($Configuration in @('Development', 'Shipping')) {
                if ($TargetType -eq 'Editor' -and $Configuration -eq 'Shipping') {
                    $Rows.Add((New-RurealTargetMatrixRow `
                        -Platform $Pair.Platform -Architecture $Pair.Architecture `
                        -TargetType $TargetType -Configuration $Configuration `
                        -Dimension $Pair.Dimension -Status 'Unsupported' -Certification $Certification `
                        -Reason 'Unreal Engine does not support the Editor Shipping configuration.'))
                    continue
                }

                $Rows.Add((New-RurealTargetMatrixRow `
                    -Platform $Pair.Platform -Architecture $Pair.Architecture `
                    -TargetType $TargetType -Configuration $Configuration `
                    -Dimension $Pair.Dimension -Status 'NotRun' -Certification $Certification `
                    -Reason "$($Pair.Platform)/$($Pair.Architecture) $TargetType $Configuration was not built, cooked, packaged or started. Only Win64/x86_64 is certified; do not treat this row as Passed."))
            }
        }
    }

    return @($Rows)
}

function Find-RurealTargetMatrixRow {
    <#
    .SYNOPSIS
        Finds one declared matrix row. Returns $null when the combination is not
        declared.
    #>
    [CmdletBinding()]
    param(
        [Parameter(Mandatory)] [object[]] $Matrix,
        [Parameter(Mandatory)] [string] $Platform,
        [Parameter(Mandatory)] [string] $Architecture,
        [Parameter(Mandatory)] [string] $TargetType,
        [Parameter(Mandatory)] [string] $Configuration
    )

    $Found = @($Matrix | Where-Object {
        [string] $_.platform -eq $Platform -and
        [string] $_.architecture -eq $Architecture -and
        [string] $_.targetType -eq $TargetType -and
        [string] $_.configuration -eq $Configuration
    })
    if ($Found.Count -eq 1) {
        return $Found[0]
    }
    return $null
}
