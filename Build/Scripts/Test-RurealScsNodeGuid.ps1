#Requires -Version 7.0
<#
.SYNOPSIS
    Reproduces the stable Rureal SCS parent-node GUID and classifies a packaged probe receipt.
.DESCRIPTION
    This is the offline verification entry for the stable parent SCS node GUID
    change. It recomputes MakeStableScsNodeGuid from RsScriptClasses.cpp without
    Unreal Engine, then classifies a Rureal.ProbePackagedScs receipt as passed,
    a stale cooked override key (recook required), a runtime identity mismatch,
    or another probe failure. It does not build, cook, launch UE, or modify
    content.
.PARAMETER ClassName
    Script class name used by the runtime descriptor. Defaults to ATestRustActor.
.PARAMETER ComponentName
    SCS component variable name. Defaults to mesh.
.PARAMETER Receipt
    Path to Saved/Rureal/PackagedScsProbe/<run-id>.txt from the packaged probe.
.PARAMETER SerializedGuid
    Optional explicit 32-digit serialized GUID to classify instead of parsing a receipt.
.PARAMETER RuntimeGuid
    Optional explicit 32-digit runtime GUID to classify instead of parsing a receipt.
.PARAMETER OutputPath
    Optional path for a JSON result record.
.PARAMETER SelfTest
    Verifies the derivation and classification against fixed vectors without UE.
#>
[CmdletBinding()]
param(
    [string] $ClassName = 'ATestRustActor',
    [string] $ComponentName = 'mesh',
    [string] $Receipt,
    [string] $SerializedGuid,
    [string] $RuntimeGuid,
    [string] $OutputPath,
    [switch] $SelfTest
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function ConvertTo-NormalizedGuid([string] $Value) {
    if ($Value -cnotmatch '\A[0-9A-Fa-f]{32}\z') {
        throw "Expected 32 hexadecimal digits: $Value"
    }
    return $Value.ToLowerInvariant()
}

function Get-StableScsNodeGuid([string] $Class, [string] $Component) {
    # Match MakeStableScsNodeGuid in RsScriptClasses.cpp:
    #   RurealSCSNodeV1|<class>|<component>, lowercased;
    #   SHA-1 of the UTF-8 identity;
    #   digest bytes 4..19 reinterpreted as little-endian uint32 A..D;
    #   each uint32 formatted as eight hex digits.
    $Identity = ("RurealSCSNodeV1|{0}|{1}" -f $Class, $Component).ToLowerInvariant()
    $Bytes = [Text.Encoding]::UTF8.GetBytes($Identity)
    $Sha1 = [Security.Cryptography.SHA1]::Create()
    try {
        $Digest = $Sha1.ComputeHash($Bytes)
    } finally {
        $Sha1.Dispose()
    }
    $Parts = foreach ($Offset in 4, 8, 12, 16) {
        [BitConverter]::ToUInt32($Digest, $Offset)
    }
    $Guid = ($Parts | ForEach-Object { $_.ToString('X8') }) -join ''
    # FComponentKey treats an all-zero GUID as unset; the C++ helper uses this
    # fixed fallback so the identity stays usable.
    if ($Guid -ceq ('0' * 32)) {
        return '52555245414c534353434e4f00000001'
    }
    return $Guid.ToLowerInvariant()
}

function Read-Receipt([string] $Path) {
    $Item = Get-Item -LiteralPath $Path -Force
    if ($Item -isnot [IO.FileInfo] -or $Item.Length -eq 0 -or
        ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a nonempty regular receipt: $Path"
    }
    return [IO.File]::ReadAllText($Item.FullName).Trim()
}

function Get-ReceiptGuids([string] $Text) {
    $Match = [regex]::Match($Text,
        'serialized\s+([0-9A-Fa-f]{32}),\s*runtime\s+([0-9A-Fa-f]{32})')
    if (-not $Match.Success) {
        return $null
    }
    return [ordered] @{
        Serialized = $Match.Groups[1].Value.ToLowerInvariant()
        Runtime = $Match.Groups[2].Value.ToLowerInvariant()
    }
}

function Get-Verdict([string] $Expected, [string] $Serialized, [string] $Runtime, [string] $Text) {
    if ([string]::IsNullOrEmpty($Text) -and [string]::IsNullOrEmpty($Serialized) -and
        [string]::IsNullOrEmpty($Runtime)) {
        return [ordered] @{
            result = 'IdentityOnly'
            recookRequired = $false
            action = 'No receipt was supplied. Use this stable GUID to inspect the cooked override key, or run the packaged probe and classify its receipt.'
        }
    }
    if ($Text -cmatch '(?m)^PASS:') {
        return [ordered] @{
            result = 'Passed'
            recookRequired = $false
            action = 'No migration required; the cooked override key matched the stable runtime parent SCS node.'
        }
    }
    if ($Text -cmatch 'no inherited SCS override record') {
        return [ordered] @{
            result = 'MissingCookedOverride'
            recookRequired = $true
            action = 'Create or recreate the inherited override against the current parent, save the Blueprint child, recook it, and rerun with a fresh run ID.'
        }
    }
    if (-not [string]::IsNullOrEmpty($Serialized) -and -not [string]::IsNullOrEmpty($Runtime)) {
        if ($Runtime -cne $Expected) {
            return [ordered] @{
                result = 'RuntimeIdentityMismatch'
                recookRequired = $false
                action = 'The runtime parent GUID is not the expected stable identity. Check the class and component names, the packaged runtime revision, and whether the package was built after the stable GUID change; do not treat this as a stale cooked key alone.'
            }
        }
        if ($Serialized -cne $Runtime) {
            return [ordered] @{
                result = 'StaleCookedOverrideKey'
                recookRequired = $true
                action = 'Recreate the inherited override against the current parent, save the Blueprint child, recook it, and rerun with a fresh run ID.'
            }
        }
        return [ordered] @{
            result = 'ProbeFailed'
            recookRequired = $false
            action = 'The serialized and runtime GUIDs match; another probe check failed. Read the receipt and LogRurealPackagedScsProbe, fix the package, and rerun with a fresh run ID.'
        }
    }
    return [ordered] @{
        result = 'ProbeFailed'
        recookRequired = $false
        action = 'The receipt does not describe a GUID match or the expected stale-key mismatch. Read the receipt and LogRurealPackagedScsProbe, fix the package, and rerun with a fresh run ID.'
    }
}

function Invoke-SelfTest {
    $Vectors = @(
        @{ Class = 'ATestRustActor'; Component = 'mesh'; Expected = 'fbdb3ea09345424bbc3ddb0e29c71f5b' },
        @{ Class = 'ARurealPackagedScsAttachmentProbe'; Component = 'ProbeArm'; Expected = '2fcfab18a0f7960f0886c44f9731149e' }
    )
    foreach ($Vector in $Vectors) {
        $Actual = Get-StableScsNodeGuid $Vector.Class $Vector.Component
        if ($Actual -cne $Vector.Expected) {
            throw "Stable SCS GUID self-test failed for $($Vector.Class)/$($Vector.Component): expected $($Vector.Expected), got $Actual"
        }
    }

    $Expected = Get-StableScsNodeGuid 'ATestRustActor' 'mesh'
    $Stale = Get-Verdict $Expected '0123456789abcdef0123456789abcdef' $Expected `
        ('FAIL: cooked Blueprint child inherited override key does not match the stable runtime parent SCS node ' +
         "(serialized 0123456789abcdef0123456789abcdef, runtime $Expected); recook required")
    if ($Stale.result -cne 'StaleCookedOverrideKey' -or -not $Stale.recookRequired) {
        throw 'Stale cooked override classification self-test failed.'
    }
    $Passed = Get-Verdict $Expected $Expected $Expected 'PASS: fixture checks completed'
    if ($Passed.result -cne 'Passed' -or $Passed.recookRequired) {
        throw 'Pass classification self-test failed.'
    }
    $Mismatch = Get-Verdict $Expected $Expected '0123456789abcdef0123456789abcdef' 'FAIL: mismatch'
    if ($Mismatch.result -cne 'RuntimeIdentityMismatch' -or $Mismatch.recookRequired) {
        throw 'Runtime identity mismatch classification self-test failed.'
    }

    Write-Output "SELF-TEST PASS: stable SCS node GUID derivation and receipt classification match $($Vectors.Count) vectors"
}

if ($SelfTest) {
    Invoke-SelfTest
    return
}

$Expected = Get-StableScsNodeGuid $ClassName $ComponentName
$Text = $null
$Serialized = $null
$Runtime = $null
$ReceiptPath = $null
if ($Receipt) {
    $Text = Read-Receipt $Receipt
    $ReceiptPath = (Get-Item -LiteralPath $Receipt -Force).FullName
    $Parsed = Get-ReceiptGuids $Text
    if ($null -ne $Parsed) {
        $Serialized = $Parsed.Serialized
        $Runtime = $Parsed.Runtime
    }
}
if ($SerializedGuid) {
    $Serialized = ConvertTo-NormalizedGuid $SerializedGuid
}
if ($RuntimeGuid) {
    $Runtime = ConvertTo-NormalizedGuid $RuntimeGuid
}

$Verdict = Get-Verdict $Expected $Serialized $Runtime $Text
$Report = [ordered] @{
    schema = 'rureal.scs-node-guid-verification.v1'
    className = $ClassName
    componentName = $ComponentName
    expectedStableGuid = $Expected
    serializedGuid = $Serialized
    runtimeGuid = $Runtime
    receipt = $ReceiptPath
    result = $Verdict.result
    recookRequired = $Verdict.recookRequired
    action = $Verdict.action
    receiptText = $Text
}

if ($OutputPath) {
    $OutputDirectory = [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($OutputPath))
    if ($OutputDirectory) {
        $null = [IO.Directory]::CreateDirectory($OutputDirectory)
    }
    $Report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $OutputPath -Encoding utf8
    Write-Output "SCS node GUID verification: $OutputPath"
}

Write-Output ("Stable SCS node GUID ({0}/{1}): {2}" -f $ClassName, $ComponentName, $Expected)
Write-Output ("Result: {0}" -f $Verdict.result)
Write-Output ("Recook required: {0}" -f $Verdict.recookRequired)
if ($Serialized) {
    Write-Output ("Serialized GUID: {0}" -f $Serialized)
}
if ($Runtime) {
    Write-Output ("Runtime GUID:    {0}" -f $Runtime)
}
Write-Output ("Action: {0}" -f $Verdict.action)

if ($Verdict.result -in @('RuntimeIdentityMismatch', 'ProbeFailed')) {
    exit 1
}
