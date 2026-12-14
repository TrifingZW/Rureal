#Requires -Version 7.0
<#
.SYNOPSIS
    UE 5.8 M5-05 single-script fixture: verify the exact deployment, not the
    presence of one matching filename among stale Game/Client/Server outputs.
    Dot-source alongside RurealReleaseTargetMatrix.ps1. No actions on import.
#>
function Get-RurealReleaseFile {
    param([string] $Path)
    $File = Get-Item -LiteralPath $Path -Force -ErrorAction Stop
    if ($File -isnot [IO.FileInfo] -or $File.Length -eq 0 -or ($File.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a nonempty regular file: $Path"
    }
    return $File
}

function Get-RurealReleaseDigest {
    param([string] $Path)
    $File = Get-RurealReleaseFile $Path
    return (Get-FileHash -LiteralPath $File.FullName -Algorithm SHA256 -ErrorAction Stop).Hash.ToLowerInvariant()
}

function Assert-RurealReleaseTargetPaths {
    <# Independently re-derive the deployment names so a matrix or resolver edit cannot silently
       move a Mac/Linux/Arm64 artifact into another target's runtime directory. #>
    param($Row)
    foreach ($Field in 'target', 'projectName', 'module', 'manifestName', 'libraryStem',
        'receiptName', 'binaryName', 'runtimeRelative', 'libraryExtension') {
        if ([string]::IsNullOrWhiteSpace([string] $Row[$Field])) {
            throw "Incomplete release target path field '$Field' for $($Row.key)"
        }
    }
    $ExpectedPrefix = if ($Row.platform -eq 'Win64') { '' } else { 'lib' }
    $ExpectedExtension = switch ($Row.platform) { 'Win64' { 'dll' } 'Mac' { 'dylib' } default { 'so' } }
    if ($Row.libraryPrefix -cne $ExpectedPrefix -or $Row.libraryExtension -cne $ExpectedExtension) {
        throw "Unexpected library identity for $($Row.key)"
    }
    $ExpectedRuntime = "Binaries/Rust/$($Row.platform)"
    if ($Row.architecture -eq 'arm64' -and $Row.platform -in @('Win64', 'Mac')) {
        $ExpectedRuntime += '/arm64'
    }
    if ($Row.runtimeRelative -cne $ExpectedRuntime) {
        throw "Unexpected runtime directory for $($Row.key): $($Row.runtimeRelative)"
    }
    $ExpectedManifest = "$($Row.module).$($Row.configuration).$($Row.targetType).RurealLoad.json"
    $ExpectedStem = $Row.libraryPrefix + $Row.module.Replace('-', '_')
    $ArchSuffix = if ($Row.platform -eq 'Win64' -and $Row.ueArchitecture -ne 'x64') { $Row.ueArchitecture } else { '' }
    $Decorated = "$($Row.target)-$($Row.platform)-$($Row.configuration)"
    $ReceiptBase = if ($Row.configuration -eq 'Development' -and -not $ArchSuffix) { $Row.target } else { $Decorated }
    $ExpectedReceipt = "$ReceiptBase$ArchSuffix.target"
    $BinaryBase = if ($Row.configuration -eq 'Development') { $Row.target } else { $Decorated }
    $ExpectedBinary = "$BinaryBase$ArchSuffix"
    if ($Row.platform -eq 'Win64') { $ExpectedBinary += '.exe' }
    if ($Row.target -cne "$($Row.projectName)$($Row.targetSuffix)" -or
        $Row.manifestName -cne $ExpectedManifest -or
        $Row.libraryStem -cne $ExpectedStem -or
        $Row.receiptName -cne $ExpectedReceipt -or
        $Row.binaryName -cne $ExpectedBinary) {
        throw "Release target path identity drifted for $($Row.key)"
    }
    return $true
}

function Get-RurealReleaseDeployment {
    <# The build tree can contain other targets. A single-module archive must contain only this pair. #>
    param([string] $ProjectDirectory, $Row, [switch] $Archive)
    $null = Assert-RurealReleaseTargetPaths $Row
    $Runtime = Join-Path $ProjectDirectory $Row.runtimeRelative
    $Manifest = Get-RurealReleaseFile (Join-Path $Runtime $Row.manifestName)
    $Data = [IO.File]::ReadAllText($Manifest.FullName) | ConvertFrom-Json -AsHashtable
    $Identity = $Data.identity
    if ($Data -isnot [Collections.IDictionary] -or $Data.schemaVersion -ne 2 -or $Data.name -cne $Row.module -or
        $Identity -isnot [Collections.IDictionary] -or $Identity.module -cne $Row.module -or
        $Identity.targetName -cne $Row.target -or $Identity.targetType -cne $Row.targetType -or
        $Identity.platform -cne $Row.platform -or $Identity.arch -cne $Row.architecture -or
        $Identity.targetTriple -cne $Row.targetTriple -or $Identity.configuration -cne $Row.configuration -or
        $Identity.profile -cne $Row.profile -or $Identity.features -isnot [array] -or
        $Identity.ueBuildId -isnot [string] -or [string]::IsNullOrWhiteSpace($Identity.ueBuildId) -or
        $Identity.schemaHash -cnotmatch '\Asha256:[0-9a-f]{64}\z' -or $Identity.schemaHash -cne $Data.schema.hash -or
        $Data.schema.shards -isnot [array] -or $Data.schema.shards.Count -eq 0 -or
        $Data.dependencies -isnot [array] -or $Data.dependencies.Count -ne 0) {
        throw "Expected a single, dependency-free schema 2 fixture for $($Row.key) in $($Manifest.FullName)."
    }
    if ($Data.libraryHash -isnot [string] -or $Data.libraryHash -cnotmatch '\Asha256:[0-9a-f]{64}\z') {
        throw "Missing library SHA-256 for $($Row.key)."
    }
    $LibraryName = "$($Row.libraryStem)-$($Data.libraryHash.Substring(7, 16)).$($Row.libraryExtension)"
    if ($Data.library -isnot [string] -or $Data.library -cne $LibraryName) {
        throw "Expected content-addressed library $LibraryName in $($Manifest.Name)."
    }
    $Library = Get-RurealReleaseFile (Join-Path $Runtime $LibraryName)
    $Digest = Get-RurealReleaseDigest $Library.FullName
    if ("sha256:$Digest" -cne $Data.libraryHash) { throw "Library digest mismatch: $LibraryName" }
    $Deployment = [ordered] @{
        manifest = $Manifest.FullName
        manifestSha256 = Get-RurealReleaseDigest $Manifest.FullName
        manifestIdentity = $Identity
        library = $Library.FullName
        librarySha256 = $Digest
        receipt = $null
        receiptSha256 = $null
        runtimeDependencies = @()
    }
    if ($Archive) {
        $Files = @(Get-ChildItem -LiteralPath (Join-Path $ProjectDirectory 'Binaries/Rust') -Recurse -Force)
        $Unexpected = @($Files | Where-Object {
            ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
            (-not $_.PSIsContainer -and $_.FullName -cnotin @($Library.FullName, $Manifest.FullName))
        })
        if ($Unexpected.Count -ne 0) { throw "Unexpected Rust archive entries: $($Unexpected.FullName -join ', ')" }
    } else {
        $Receipt = Get-RurealReleaseFile (Join-Path $ProjectDirectory "Binaries/$($Row.platform)/$($Row.receiptName)")
        $Target = [IO.File]::ReadAllText($Receipt.FullName) | ConvertFrom-Json -AsHashtable
        if ($Target.TargetName -cne $Row.target -or $Target.TargetType -cne $Row.targetType -or
            $Target.Configuration -cne $Row.configuration -or $Target.Platform -cne $Row.platform -or
            $Target.Architecture -cne $Row.ueArchitecture -or $Target.Version.BuildId -cne $Identity.ueBuildId) {
            throw "Receipt does not match deployed identity for $($Row.key): $($Receipt.FullName)"
        }
        $Expected = @($Manifest.Name, $Library.Name) | ForEach-Object { '$(ProjectDir)/' + $Row.runtimeRelative + '/' + $_ }
        $RuntimeEntries = @($Target.RuntimeDependencies | Where-Object { $_.Path -match '[/\\]Binaries[/\\]Rust[/\\]' })
        $Paths = @($RuntimeEntries | ForEach-Object {
            if ($_.Type -cne 'NonUFS') { throw "Expected NonUFS dependency: $($_.Path)" }
            $_.Path.Replace('\', '/')
        })
        if ($Paths.Count -ne 2 -or $Expected[0] -cnotin $Paths -or $Expected[1] -cnotin $Paths) {
            throw "Expected exactly the target manifest and library as Rust NonUFS dependencies in $($Receipt.FullName)."
        }
        $Deployment.receipt = $Receipt.FullName
        $Deployment.receiptSha256 = Get-RurealReleaseDigest $Receipt.FullName
        $Deployment.runtimeDependencies = $Paths
    }
    return $Deployment
}

function Save-RurealReleaseTargetCapture {
    <# Freeze the files consumed by the offline M6-06 reader before another UHT invocation.
       The Cargo source is the xtask --target-dir output, never the deployed copy. #>
    param([string] $ProjectDirectory, [string] $ReviewDirectory, $Row, $Deployment)
    $Name = "$($Row.targetType)-$($Row.configuration)"
    $Base = Join-Path $ReviewDirectory $Name
    if (Test-Path -LiteralPath $Base) { throw "Refusing to reuse a target capture: $Base" }
    $Reflection = Join-Path $ProjectDirectory 'Intermediate/Rureal/Reflection'
    if ($env:RUREAL_REFLECTION_DIR) {
        if (-not [IO.Path]::IsPathFullyQualified($env:RUREAL_REFLECTION_DIR)) {
            throw 'For a review capture RUREAL_REFLECTION_DIR must be an absolute path.'
        }
        $Reflection = $env:RUREAL_REFLECTION_DIR
    } elseif (Test-Path -LiteralPath (Join-Path $Reflection 'Targets')) {
        $Reflection = Join-Path $Reflection "Targets/$($Row.platform)/$($Row.architecture)/$($Row.target)/$($Row.configuration)/$($Row.targetType)"
        $null = Get-RurealReleaseFile (Join-Path $Reflection 'RurealSchema.json')
    }
    $CargoName = "$($Row.libraryStem).$($Row.libraryExtension)"
    $CargoRoot = Join-Path $ProjectDirectory "Intermediate/Rureal/Cargo/$($Row.target)/$($Row.targetType)/$($Row.configuration)"
    $Cargo = Join-Path $CargoRoot "$($Row.targetTriple)/$($Row.profile)/$CargoName"
    if ((Get-RurealReleaseDigest $Cargo) -cne $Deployment.librarySha256) {
        throw "Cargo output does not match the deployed library for $Name."
    }
    $Copies = [ordered] @{
        "Binaries/$($Row.platform)/$($Row.receiptName)" = $Deployment.receipt
        "$($Row.runtimeRelative)/$($Row.manifestName)" = $Deployment.manifest
        "$($Row.runtimeRelative)/$([IO.Path]::GetFileName($Deployment.library))" = $Deployment.library
        "$($Row.profile)/$CargoName" = $Cargo
    }
    $Manifest = [IO.File]::ReadAllText($Deployment.manifest) | ConvertFrom-Json -AsHashtable
    $Shards = @(Get-ChildItem -LiteralPath $Reflection -File -Force -Filter '*.rureal.json')
    if ($Shards.Count -eq 0 -or $Shards.Count -ne $Manifest.schema.shards.Count) {
        throw "Inconsistent reflection corpus size for $Name."
    }
    $Hashes = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
    foreach ($Shard in $Manifest.schema.shards) { $Hashes.Add($Shard.name, $Shard.hash) }
    foreach ($File in $Shards) {
        if (-not $Hashes.ContainsKey($File.Name)) { throw "Unexpected shard for ${Name}: $($File.Name)" }
        $Copies.Add("Reflection/$($File.Name)", $File.FullName)
    }
    $Published = Join-Path $Reflection 'RurealSchema.json'
    if (Test-Path -LiteralPath $Published) { $Copies.Add('Reflection/RurealSchema.json', $Published) }
    foreach ($Relative in $Copies.Keys) {
        $SourceFile = Get-RurealReleaseFile $Copies[$Relative]
        $Destination = Join-Path $Base $Relative
        $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Destination))
        [IO.File]::Copy($SourceFile.FullName, $Destination, $false)
        if ($Relative.EndsWith('.rureal.json', [StringComparison]::Ordinal) -and
            ('sha256:' + (Get-RurealReleaseDigest $Destination)) -cne $Hashes[$SourceFile.Name]) {
            throw "Reflection shard changed before capture: $($SourceFile.Name)"
        }
    }
    $Frozen = Get-RurealReleaseDeployment $Base $Row
    foreach ($Field in 'manifestSha256', 'librarySha256', 'receiptSha256') {
        if ($Frozen[$Field] -cne $Deployment[$Field]) { throw "Capture mismatch: $Name $Field" }
    }
    $CargoHash = Get-RurealReleaseDigest (Join-Path $Base "$($Row.profile)/$CargoName")
    if ($CargoHash -cne $Frozen.librarySha256) { throw "Cargo output changed before capture: $Name" }
    return [ordered] @{
        directory = $Base
        cargoSource = $Cargo
        cargoSha256 = $CargoHash
        reflectionSource = $Reflection
        shardCount = $Shards.Count
        publishedIdentity = $Copies.Contains('Reflection/RurealSchema.json')
    }
}

function Get-RurealReleaseArchiveLayout {
    <# Resolve only the selected inner binary, never a bootstrapper or arbitrary executable from JSON. #>
    param([string] $Archive, $Row)
    $null = Assert-RurealReleaseTargetPaths $Row
    $Root = Join-Path $Archive $Row.projectName
    $Binary = Join-Path $Root "Binaries/$($Row.platform)/$($Row.binaryName)"
    if ($Row.platform -eq 'Mac') {
        # Modern Xcode packaging puts the runnable bundle at archive root. Some
        # archive layouts use a project-named bundle even for Shipping.
        $Names = @(@($Row.binaryName, $Row.projectName) | Select-Object -Unique)
        $Bundles = @(foreach ($Name in $Names) {
            $App = Join-Path $Archive "$Name.app/Contents"
            $Exe = Join-Path $App "MacOS/$Name"
            $UEProject = Join-Path $App "UE/$($Row.projectName)"
            if ((Test-Path -LiteralPath $Exe -PathType Leaf) -and (Test-Path -LiteralPath $UEProject -PathType Container)) {
                [ordered] @{ project = $UEProject; executable = $Exe }
            }
        })
        if ($Bundles.Count -ne 1) { throw "Expected exactly one runnable Mac app for $($Row.key)." }
        return $Bundles[0]
    }
    return [ordered] @{ project = $Root; executable = $Binary }
}
