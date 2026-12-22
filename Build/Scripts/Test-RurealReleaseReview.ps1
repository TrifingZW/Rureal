#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$PipelineDirectory
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Read-only release review evidence reader. It opens files under one frozen
# pipeline directory only: no writes, no Unreal, no Cargo, no directory cleanup,
# and no commands recorded in the report are executed.

function Fail {
    param([Parameter(Mandatory)][string]$Message)
    throw $Message
}

function Get-RequiredField {
    param(
        [Parameter(Mandatory)][object]$Object,
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Context
    )
    if ($Object -isnot [System.Collections.IDictionary]) {
        Fail "$Context must be a JSON object."
    }
    if (-not $Object.Contains($Name)) {
        Fail "$Context is missing required field '$Name'."
    }
    return ,$Object[$Name]
}

function Get-RequiredString {
    param(
        [Parameter(Mandatory)][object]$Object,
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Context
    )
    $value = Get-RequiredField $Object $Name $Context
    if ($value -isnot [string] -or [string]::IsNullOrWhiteSpace($value)) {
        Fail "$Context.$Name must be a non-empty string."
    }
    return $value
}

function Get-RequiredList {
    param(
        [Parameter(Mandatory)][object]$Object,
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Context,
        [switch]$AllowEmpty
    )
    $value = Get-RequiredField $Object $Name $Context
    if ($value -isnot [System.Collections.IList]) {
        Fail "$Context.$Name must be a JSON array."
    }
    if (-not $AllowEmpty -and $value.Count -eq 0) {
        Fail "$Context.$Name must not be empty."
    }
    return $value
}

function Assert-RelativePathText {
    param(
        [Parameter(Mandatory)][string]$Value,
        [Parameter(Mandatory)][string]$Context
    )
    if ([string]::IsNullOrWhiteSpace($Value)) {
        Fail "$Context must be a non-empty relative path."
    }
    if ($Value.IndexOfAny([char[]]"`r`n`t") -ge 0) {
        Fail "$Context contains a control character."
    }
    $normalized = $Value -replace '\\', '/'
    if ($normalized.StartsWith('/') -or $normalized -match '^[A-Za-z]:') {
        Fail "$Context must be relative, not absolute: '$Value'."
    }
    if ($normalized -match '(^|/)\.\.($|/)' -or $normalized -match '(^|/)\.($|/)') {
        Fail "$Context must not contain '.' or '..' segments: '$Value'."
    }
    if ($normalized -match '//') {
        Fail "$Context must not contain empty path segments: '$Value'."
    }
    return $normalized
}

function Resolve-EvidenceFile {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string]$RelativePath,
        [Parameter(Mandatory)][string]$Context
    )
    $normalized = Assert-RelativePathText $RelativePath $Context
    $fullPath = [System.IO.Path]::GetFullPath(
        [System.IO.Path]::Combine($Root, $normalized))
    $rootPrefix = $Root.TrimEnd(
        [System.IO.Path]::DirectorySeparatorChar,
        [System.IO.Path]::AltDirectorySeparatorChar) + [System.IO.Path]::DirectorySeparatorChar
    if (-not $fullPath.StartsWith($rootPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
        Fail "$Context escapes the frozen pipeline directory: '$RelativePath'."
    }
    if (-not (Test-Path -LiteralPath $fullPath -PathType Leaf)) {
        Fail "$Context file is missing: '$RelativePath'."
    }
    $attributes = [System.IO.File]::GetAttributes($fullPath)
    if (($attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        Fail "$Context must not reference a symbolic link or reparse point: '$RelativePath'."
    }
    return $fullPath
}

function Get-Sha256Prefixed {
    param([Parameter(Mandatory)][string]$Path)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $stream = [System.IO.File]::OpenRead($Path)
    try {
        $digest = $sha.ComputeHash($stream)
    }
    finally {
        $stream.Dispose()
        $sha.Dispose()
    }
    return 'sha256:' + [System.Convert]::ToHexString($digest).ToLowerInvariant()
}

$script:VerifiedEvidenceFiles = [System.Collections.Generic.HashSet[string]]::new(
    [System.StringComparer]::OrdinalIgnoreCase)

function Assert-EvidenceReference {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][object]$Item,
        [Parameter(Mandatory)][string]$Context
    )
    $relative = Assert-RelativePathText (Get-RequiredString $Item 'path' $Context) "$Context.path"
    $expectedHash = Get-RequiredString $Item 'sha256' $Context
    if ($expectedHash -notmatch '^sha256:[0-9a-f]{64}$') {
        Fail "$Context.sha256 must be sha256:<64 lowercase hex>: '$expectedHash'."
    }
    $fullPath = Resolve-EvidenceFile $Root $relative $Context
    $actualHash = Get-Sha256Prefixed $fullPath
    if (-not [string]::Equals($actualHash, $expectedHash, [System.StringComparison]::Ordinal)) {
        Fail "$Context hash mismatch for '$relative': manifest $expectedHash, actual $actualHash."
    }
    [void]$script:VerifiedEvidenceFiles.Add($fullPath)
    return [pscustomobject]@{
        Relative = $relative
        FullPath = $fullPath
        Sha256 = $actualHash
    }
}

function Assert-BooleanTrue {
    param(
        [Parameter(Mandatory)][object]$Object,
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Context
    )
    $value = Get-RequiredField $Object $Name $Context
    if ($value -isnot [bool] -or -not $value) {
        Fail "$Context.$Name must be true."
    }
}

function Read-PathSet {
    param(
        [Parameter(Mandatory)][object]$Object,
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Context
    )
    $list = Get-RequiredList $Object $Name $Context -AllowEmpty
    $set = [System.Collections.Generic.HashSet[string]]::new(
        [System.StringComparer]::OrdinalIgnoreCase)
    $normalizedList = [System.Collections.Generic.List[string]]::new()
    foreach ($item in $list) {
        if ($item -isnot [string]) {
            Fail "$Context.$Name entries must be strings."
        }
        $path = Assert-RelativePathText $item "$Context.$Name"
        if (-not $set.Add($path)) {
            Fail "$Context.$Name lists '$path' more than once."
        }
        $normalizedList.Add($path)
    }
    return [pscustomobject]@{
        Set = $set
        List = $normalizedList
    }
}

try {
    $root = [System.IO.Path]::GetFullPath($PipelineDirectory)
    if (-not (Test-Path -LiteralPath $root -PathType Container)) {
        Fail "Pipeline directory does not exist: '$PipelineDirectory'."
    }
    $rootAttributes = [System.IO.File]::GetAttributes($root)
    if (($rootAttributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        Fail "Pipeline directory must not be a symbolic link or reparse point: '$PipelineDirectory'."
    }

    $manifestPath = [System.IO.Path]::Combine($root, 'release-review.json')
    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
        Fail "Missing frozen manifest 'release-review.json' under '$root'."
    }
    try {
        $manifest = [System.IO.File]::ReadAllText($manifestPath) | ConvertFrom-Json -AsHashtable
    }
    catch {
        Fail "Invalid JSON in release-review.json: $($_.Exception.Message)"
    }
    if ($manifest -isnot [System.Collections.IDictionary]) {
        Fail 'release-review.json root must be a JSON object.'
    }

    $schemaVersion = Get-RequiredField $manifest 'schemaVersion' 'release-review.json'
    if (-not ($schemaVersion -is [int] -or $schemaVersion -is [long]) -or
        [int64]$schemaVersion -ne 1) {
        Fail 'release-review.json schemaVersion must be 1.'
    }
    $pipeline = Get-RequiredString $manifest 'pipeline' 'release-review.json'
    if (-not [string]::Equals($pipeline, 'M5-05', [System.StringComparison]::Ordinal)) {
        Fail "release-review.json pipeline must be 'M5-05'; found '$pipeline'."
    }
    Assert-BooleanTrue $manifest 'frozen' 'release-review.json'

    $roundDefinitions = [ordered]@{
        'declaration-to-generated' = @('sources', 'generated', 'hostMarshaling')
        'failure-to-rollback' = @('failures', 'diagnostics', 'rollback')
        'clean-build-to-package' = @('build', 'targetSnapshots', 'abiDescriptors', 'cargoArtifacts', 'packagingManifests')
    }
    $rounds = Get-RequiredList $manifest 'rounds' 'release-review.json'
    if ($rounds.Count -ne 3) {
        Fail "release-review.json rounds must contain exactly 3 entries; found $($rounds.Count)."
    }

    $roundIds = [System.Collections.Generic.HashSet[string]]::new(
        [System.StringComparer]::Ordinal)
    $roundFiles = @{}
    $roundOwners = [System.Collections.Generic.Dictionary[string, string]]::new(
        [System.StringComparer]::OrdinalIgnoreCase)

    foreach ($round in $rounds) {
        if ($round -isnot [System.Collections.IDictionary]) {
            Fail 'Each rounds entry must be a JSON object.'
        }
        $roundId = Get-RequiredString $round 'id' 'rounds entry'
        if (-not $roundDefinitions.Contains($roundId)) {
            Fail "Unknown round id '$roundId'."
        }
        if (-not $roundIds.Add($roundId)) {
            Fail "Duplicate round id '$roundId'."
        }

        $files = [System.Collections.Generic.HashSet[string]]::new(
            [System.StringComparer]::OrdinalIgnoreCase)
        foreach ($category in $roundDefinitions[$roundId]) {
            $items = Get-RequiredList $round $category "round '$roundId'"
            foreach ($item in $items) {
                $reference = Assert-EvidenceReference $root $item "round '$roundId'.$category"
                if (-not $files.Add($reference.Relative)) {
                    Fail "round '$roundId' lists evidence '$($reference.Relative)' more than once."
                }
                if ($roundOwners.ContainsKey($reference.Relative)) {
                    $owner = $roundOwners[$reference.Relative]
                    if (-not [string]::Equals($owner, $roundId, [System.StringComparison]::Ordinal)) {
                        Fail "Evidence file '$($reference.Relative)' is reused across independent rounds '$owner' and '$roundId'."
                    }
                }
                else {
                    $roundOwners.Add($reference.Relative, $roundId)
                }
            }
        }
        $roundFiles[$roundId] = $files
    }
    foreach ($expectedRound in $roundDefinitions.Keys) {
        if (-not $roundIds.Contains($expectedRound)) {
            Fail "Missing required round '$expectedRound'."
        }
    }

    $crossReferences = Get-RequiredList $manifest 'crossReferences' 'release-review.json'
    $crossReferenceIds = [System.Collections.Generic.HashSet[string]]::new(
        [System.StringComparer]::Ordinal)
    $coveredRounds = [System.Collections.Generic.HashSet[string]]::new(
        [System.StringComparer]::Ordinal)
    $crossReferenceCount = 0
    foreach ($entry in $crossReferences) {
        if ($entry -isnot [System.Collections.IDictionary]) {
            Fail 'Each crossReferences entry must be a JSON object.'
        }
        $entryId = Get-RequiredString $entry 'id' 'crossReferences entry'
        if (-not $crossReferenceIds.Add($entryId)) {
            Fail "Duplicate crossReferences id '$entryId'."
        }
        $context = "crossReferences entry '$entryId'"
        $roundId = Get-RequiredString $entry 'round' $context
        if (-not $roundDefinitions.Contains($roundId)) {
            Fail "$context references unknown round '$roundId'."
        }
        [void](Get-RequiredString $entry 'difference' $context)

        $source = Assert-EvidenceReference $root `
            (Get-RequiredField $entry 'source' $context) "$context.source"
        $target = Assert-EvidenceReference $root `
            (Get-RequiredField $entry 'target' $context) "$context.target"
        [void](Assert-EvidenceReference $root `
            (Get-RequiredField $entry 'destination' $context) "$context.destination")

        $allowed = $roundFiles[$roundId]
        if (-not $allowed.Contains($source.Relative)) {
            Fail "$context.source '$($source.Relative)' is not evidence of round '$roundId'."
        }
        if (-not $allowed.Contains($target.Relative)) {
            Fail "$context.target '$($target.Relative)' is not evidence of round '$roundId'."
        }
        [void]$coveredRounds.Add($roundId)
        $crossReferenceCount++
    }
    foreach ($expectedRound in $roundDefinitions.Keys) {
        if (-not $coveredRounds.Contains($expectedRound)) {
            Fail "crossReferences does not cover round '$expectedRound'."
        }
    }

    $worktree = Get-RequiredField $manifest 'worktree' 'release-review.json'
    if ($worktree -isnot [System.Collections.IDictionary]) {
        Fail 'release-review.json worktree must be a JSON object.'
    }
    $expectedWorktree = Read-PathSet $worktree 'expected' 'worktree'
    $observedWorktree = Read-PathSet $worktree 'observed' 'worktree'
    $missingObserved = @($expectedWorktree.Set | Where-Object { -not $observedWorktree.Set.Contains($_) } | Sort-Object)
    $extraObserved = @($observedWorktree.Set | Where-Object { -not $expectedWorktree.Set.Contains($_) } | Sort-Object)
    if ($missingObserved.Count -gt 0 -or $extraObserved.Count -gt 0) {
        $details = [System.Collections.Generic.List[string]]::new()
        if ($missingObserved.Count -gt 0) {
            $details.Add('missing observed: ' + ($missingObserved -join ', '))
        }
        if ($extraObserved.Count -gt 0) {
            $details.Add('unexpected observed: ' + ($extraObserved -join ', '))
        }
        Fail "Worktree is not expected-only ($($details -join '; '))."
    }

    $retiredPaths = Get-RequiredList $manifest 'retiredPaths' 'release-review.json' -AllowEmpty
    $retiredPathSet = [System.Collections.Generic.HashSet[string]]::new(
        [System.StringComparer]::OrdinalIgnoreCase)
    foreach ($entry in $retiredPaths) {
        if ($entry -isnot [System.Collections.IDictionary]) {
            Fail 'Each retiredPaths entry must be a JSON object.'
        }
        $context = 'retiredPaths entry'
        $path = Assert-RelativePathText (Get-RequiredString $entry 'path' $context) "$context.path"
        if (-not $retiredPathSet.Add($path)) {
            Fail "Duplicate retired path '$path'."
        }
        Assert-BooleanTrue $entry 'removed' "$context '$path'"
        [void](Assert-EvidenceReference $root `
            (Get-RequiredField $entry 'evidence' "$context '$path'") "$context '$path'.evidence")
        if ($observedWorktree.Set.Contains($path)) {
            Fail "Retired path '$path' still appears in worktree.observed."
        }
    }

    $temporarySwitches = Get-RequiredList $manifest 'temporarySwitches' 'release-review.json' -AllowEmpty
    $switchNames = [System.Collections.Generic.HashSet[string]]::new(
        [System.StringComparer]::Ordinal)
    foreach ($entry in $temporarySwitches) {
        if ($entry -isnot [System.Collections.IDictionary]) {
            Fail 'Each temporarySwitches entry must be a JSON object.'
        }
        $context = 'temporarySwitches entry'
        $name = Get-RequiredString $entry 'name' $context
        if ($name -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
            Fail "$context name '$name' is not a valid switch identifier."
        }
        if (-not $switchNames.Add($name)) {
            Fail "Duplicate temporary switch '$name'."
        }
        Assert-BooleanTrue $entry 'removed' "$context '$name'"
        [void](Assert-EvidenceReference $root `
            (Get-RequiredField $entry 'evidence' "$context '$name'") "$context '$name'.evidence")
    }

    Write-Output (
        "Release review evidence: pipeline $pipeline, schema v$schemaVersion, " +
        '3 independent rounds, ' +
        "$crossReferenceCount cross-references covering all rounds, " +
        "$($retiredPathSet.Count) retired path(s), $($switchNames.Count) temporary switch(es), " +
        "$($script:VerifiedEvidenceFiles.Count) evidence file(s) hash-verified.")
    Write-Output (
        'Evidence-only reader: files were opened read-only under the frozen pipeline directory; ' +
        'no Unreal, Cargo, directory cleanup or commands recorded in the report were executed; ' +
        'this does not promote a target or certify a release.')
}
catch {
    [Console]::Error.WriteLine("Release review evidence rejected: $($_.Exception.Message)")
    exit 1
}
