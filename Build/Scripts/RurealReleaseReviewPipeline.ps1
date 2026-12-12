#Requires -Version 7.0
# Offline M6-06 reader for the existing M5-05 v3 pipeline. No runner is invoked.
function Assert-ReviewText($Value, [string] $Label) {
    if ($Value -isnot [string] -or [string]::IsNullOrWhiteSpace($Value) -or $Value -cne $Value.Trim() -or
        $Value -match '^(NotRun|Skipped|Blocked|Failed|TBD|N/A)$') {
        throw "Missing $Label"
    }
}

function Assert-ReviewFields($Record, $Expected, [string] $Label) {
    if ($Record -isnot [Collections.IDictionary]) { throw "Missing $Label object" }
    foreach ($Key in $Expected.Keys) {
        # In particular, neither "false" nor a non-empty array is a JSON true.
        if (!$Record.Contains($Key) -or ![object]::Equals($Record[$Key], $Expected[$Key])) {
            throw "Unexpected $Label.$Key (expected '$($Expected[$Key])', got '$($Record[$Key])')"
        }
    }
}

function Get-ReviewIndex($Rows, [string] $Field, [int] $Count, [switch] $ByConfiguration) {
    if ($Count -le 0 -or $Rows -isnot [array] -or $Rows.Count -ne $Count) { throw "Expected $Count rows by $Field" }
    $Index = @{}
    foreach ($Row in $Rows) {
        if ($Row -isnot [Collections.IDictionary]) { throw "Expected object in $Field rows" }
        $Key = $Row[$Field]
        Assert-ReviewText $Key $Field
        if ($ByConfiguration) { $Key += '|' + $Row.configuration }
        if ($Index.ContainsKey($Key)) { throw "Duplicate $Field row: $Key" }
        $Index.Add($Key, $Row)
    }
    return $Index
}

function Get-ReviewFile([string] $Base, $Name) {
    Assert-ReviewText $Name 'relative file'
    if ($Name -match '(^|[\\/])(\.{0,2}|[^\\/]*[. ])([\\/]|$)|[:\x00-\x1f]') { throw "Invalid evidence path: $Name" }
    $File = [IO.FileInfo]::new([IO.Path]::Combine($Base, $Name))
    for ($Item = $File; $null -ne $Item; $Item = [IO.Directory]::GetParent($Item.FullName)) {
        if ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Missing or linked evidence: $Item" }
    }
    if (!$File.Exists -or !$File.Length) { throw "Missing or empty evidence: $File" }
    return $File.FullName
}

# Report absolute paths describe the producer. Compare them, but only open
# files under the caller-selected evidence root, never the original checkout.
function Assert-ReviewPath($Value, [string] $Expected, [string] $Label) {
    Assert-ReviewText $Value $Label
    $Comparison = if ($IsWindows) { [StringComparison]::OrdinalIgnoreCase } else { [StringComparison]::Ordinal }
    if (![IO.Path]::IsPathFullyQualified($Value) -or
        ![IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($Value)).Equals(
            [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($Expected)), $Comparison)) {
        throw "Wrong $Label path: $Value (expected $Expected)"
    }
}

function Assert-ReviewList($Actual, $Expected, [string] $Label) {
    if ($Actual -isnot [array] -or $Actual.Length -ne $Expected.Length) { throw "Wrong $Label list" }
    for ($i = 0; $i -lt $Actual.Length; $i++) {
        if ($Actual[$i] -isnot [string] -or !$Actual[$i].Equals($Expected[$i])) { throw "Wrong $Label item $i" }
    }
}

function Assert-ReviewHash([string] $File, $Expected) {
    if ($Expected -isnot [string] -or (Get-RurealReleaseDigest $File) -cne $Expected) { throw "Digest mismatch: $File" }
}

# ConvertFrom-Json silently replaces duplicate keys. Use Add and keep JSON
# arrays (including singletons) intact; evidence counters are integral.
function Convert-ReviewValue([Text.Json.JsonElement] $Node) {
    switch ($Node.ValueKind.ToString()) {
        Object {
            $Map = [ordered] @{}
            foreach ($Property in $Node.EnumerateObject()) { $Map.Add($Property.Name, (Convert-ReviewValue $Property.Value)) }
            return $Map
        }
        Array { return ,@(foreach ($Child in $Node.EnumerateArray()) { Convert-ReviewValue $Child }) }
        String { return $Node.GetString() }
        Number {
            # Preserve numeric types: a non-integral receipt field is legal,
            # but neither 0.0 nor a string is a recorded integer exit code.
            $Integer = 0L
            if ($Node.TryGetInt64([ref] $Integer)) { return $Integer }
            return $Node.GetDouble()
        }
        Null { return $null }
        default { return $Node.GetBoolean() }
    }
}

function Read-ReviewJson([string] $File) {
    $Document = [Text.Json.JsonDocument]::Parse([IO.File]::ReadAllText($File))
    try {
        if ($Document.RootElement.ValueKind -ne 'Object') { throw "Expected JSON object: $File" }
        Convert-ReviewValue $Document.RootElement
    } finally { $Document.Dispose() }
}

function Assert-ReviewEngine($Version) {
    $Series = "$($Version.MajorVersion).$($Version.MinorVersion)"
    if ($Series -cne $script:RurealCertifiedEngineVersion -or
        "$Series.$($Version.PatchVersion)-$($Version.Changelist)$($Version.BranchName)" -cne $EngineBuild) {
        throw "Wrong UE build: expected $EngineBuild"
    }
}

function Assert-ReviewDeployment($Recorded, $Frozen, [string] $Label) {
    Assert-ReviewFields $Recorded @{
        manifestSha256 = $Frozen.manifestSha256; librarySha256 = $Frozen.librarySha256; receiptSha256 = $Frozen.receiptSha256
    } $Label
    $ProjectDir = [IO.Path]::GetDirectoryName($Pipeline.project)
    foreach ($Key in 'manifest', 'library', 'receipt') {
        $Relative = [IO.Path]::GetRelativePath($CaptureDir, $Frozen[$Key])
        Assert-ReviewPath $Recorded[$Key] ([IO.Path]::Combine($ProjectDir, $Relative)) "$Label.$Key"
    }
    Assert-ReviewList $Recorded.runtimeDependencies $Frozen.runtimeDependencies "$Label.runtimeDependencies"
    Assert-ReviewFields $Recorded.manifestIdentity $Identity $Label
    Assert-ReviewList $Recorded.manifestIdentity.features $Manifest.identity.features "$Label.features"
}

function Assert-ReviewCapture($Capture, $Spec, $Expected, [string] $Label) {
    Assert-ReviewFields $Capture $Expected "$Label.capture"
    Assert-ReviewPath $Capture.directory $CaptureDir "$Label.capture.directory"
    $Output = "Intermediate/Rureal/Cargo/$($Spec.target)/$($Spec.targetType)/$($Spec.configuration)"
    $Source = "$Output/$($Spec.targetTriple)/$($Spec.profile)/$($Spec.libraryStem).$($Spec.libraryExtension)"
    Assert-ReviewPath $Capture.cargoSource ([IO.Path]::Combine([IO.Path]::GetDirectoryName($Pipeline.project), $Source)) "$Label.cargoSource"
    # An explicit RUREAL_REFLECTION_DIR can be outside the checkout. Do not
    # infer an exporter identity for an unlabelled, serial legacy capture.
    Assert-ReviewText $Capture.reflectionSource "$Label.reflectionSource"
    if (![IO.Path]::IsPathFullyQualified($Capture.reflectionSource)) { throw "Relative reflectionSource: $Label" }
    $Source = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($Capture.reflectionSource)).Replace('\', '/')
    $TargetsRoot = [IO.Path]::Combine([IO.Path]::GetDirectoryName($Pipeline.project), 'Intermediate/Rureal/Reflection/Targets')
    $Prefix = [IO.Path]::GetFullPath($TargetsRoot).Replace('\', '/') + '/'
    $Suffix = "$($Spec.platform)/$($Spec.architecture)/$($Spec.target)/$($Spec.configuration)/$($Spec.targetType)"
    if ($Source.StartsWith($Prefix, [StringComparison]::OrdinalIgnoreCase) -and
        (!$Source.Substring($Prefix.Length).Equals($Suffix) -or !$Capture.publishedIdentity)) {
        throw "Wrong target-specific reflectionSource: $Label"
    }
}

function Get-TargetLinks($Row, $Spec, $Deployment, $Cook, $Startup) {
    $Config = $Row.configuration
    $Type = $Row.targetType
    $Base = "review/$Type-$Config"
    $ManifestName = $Spec.manifestName
    $CaptureDir = Join-Path $Root $Base
    $File = Get-ReviewFile $Root "$Base/$($Spec.runtimeRelative)/$ManifestName"
    $TargetReceipt = Get-ReviewFile $Root "$Base/Binaries/$($Row.platform)/$($Spec.receiptName)"
    $Manifest = Read-ReviewJson $File
    $Cargo = Get-ReviewFile $Root "$Base/$($Spec.profile)/$($Spec.libraryStem).$($Spec.libraryExtension)"
    $Hash = Get-RurealReleaseDigest $Cargo
    Assert-ReviewText $Manifest.library 'library name'
    $Library = $Manifest.library
    $null = Get-ReviewFile $Root "$Base/$($Spec.runtimeRelative)/$Library"
    # Reuse M5-05's receipt, NonUFS and load-manifest contract on a frozen
    # per-target capture. Never follow an absolute filename from the report.
    $Frozen = Get-RurealReleaseDeployment $CaptureDir $Spec
    $ManifestHash = $Frozen.manifestSha256
    $Digests = @{ manifestSha256 = $ManifestHash; librarySha256 = $Hash }
    Assert-ReviewFields $Frozen $Digests $Base
    $Reflection = Join-Path $CaptureDir 'Reflection'
    # xtask/src/identity.rs::collect_schema hashes raw bytes, then UTF-8
    # name NUL sha256:hex LF in sorted order. Never accept just a shard count.
    if ($Manifest.schema.shards -isnot [array] -or !$Manifest.schema.shards.Length) { throw "Missing shard list: $File" }
    $null = Get-ReviewFile $Reflection $Manifest.schema.shards[0].name
    [string[]] $Names = @(Get-ChildItem -LiteralPath $Reflection -File -Force -Filter '*.rureal.json' | ForEach-Object Name)
    if (!$Names.Length) { throw "Missing reflection shards: $Base" }
    [array]::Sort($Names, [StringComparer]::Ordinal)
    $Shards = Get-ReviewIndex $Manifest.schema.shards 'name' $Names.Length
    $HasIdentity = Test-Path -LiteralPath (Join-Path $Reflection 'RurealSchema.json')
    $CaptureFields = @{ cargoSha256 = $Hash; shardCount = [long] $Names.Length; publishedIdentity = $HasIdentity }
    foreach ($Record in $Deployment, $Row.provenance.deployment) {
        Assert-ReviewCapture $Record.capture $Spec $CaptureFields $Base
    }
    Assert-ReviewPath $Row.provenance.deployment.capture.reflectionSource $Deployment.capture.reflectionSource 'reflectionSource'
    $SnapshotIdentity = $null
    $Published = $null
    if ($HasIdentity) {
        $Snapshot = Read-ReviewJson (Get-ReviewFile $Reflection 'RurealSchema.json')
        # Match xtask's optional UHT metadata; no absent field is an assertion.
        if ($Snapshot.Contains('identity')) {
            if ($Snapshot.identity -isnot [Collections.IDictionary]) { throw "Invalid UHT identity: $Base" }
            $SnapshotIdentity = $Snapshot.identity
            foreach ($Key in 'platform', 'configuration', 'targetName', 'targetType', 'targetTriple', 'ueBuildId', 'schemaHash', 'module', 'profile') {
                if ($Snapshot.identity.Contains($Key)) { Assert-ReviewFields $Snapshot.identity @{ $Key = $Manifest.identity[$Key] } 'UHT identity' }
            }
            if ($Snapshot.identity.Contains('arch')) {
                $Aliases = if ($Spec.architecture -eq 'x86_64') { 'x86_64', 'x64', 'amd64' } else { 'arm64', 'aarch64' }
                if ($Snapshot.identity.arch -isnot [string] -or $Snapshot.identity.arch -notin $Aliases) { throw "Wrong UHT architecture: $Base" }
            }
        }
        if ($Snapshot.Contains('shards')) { $Published = Get-ReviewIndex $Snapshot.shards 'name' $Names.Length }
    }
    $Aggregate = [Text.StringBuilder]::new()
    foreach ($Name in $Names) {
        $Digest = 'sha256:' + (Get-RurealReleaseDigest (Get-ReviewFile $Reflection $Name))
        Assert-ReviewFields $Shards[$Name] @{ name = $Name; hash = $Digest } $Base
        if ($Published) { Assert-ReviewFields $Published[$Name] @{ name = $Name; hash = $Digest } 'UHT shard' }
        $null = $Aggregate.Append("$Name`0$Digest`n")
    }
    $Sha = [Security.Cryptography.SHA256]::Create()
    try { $Bytes = $Sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Aggregate.ToString())) } finally { $Sha.Dispose() }
    $Schema = 'sha256:' + [BitConverter]::ToString($Bytes).Replace('-', '').ToLowerInvariant()
    Assert-ReviewFields $Manifest.schema @{ hash = $Schema } $File
    $Identity = @{
        module = $Spec.module; ueBuildId = (Read-ReviewJson $TargetReceipt).Version.BuildId; platform = $Row.platform; arch = $Row.architecture
        targetTriple = $Spec.targetTriple; profile = $Spec.profile; targetName = $Row.target; targetType = $Type; configuration = $Config; schemaHash = $Schema
    }
    Assert-ReviewText $Identity.ueBuildId 'UBT receipt BuildId'
    Assert-ReviewFields $Manifest.identity $Identity $File
    Assert-ReviewDeployment $Deployment $Frozen "UBT deployment $Base"
    Assert-ReviewDeployment $Row.provenance.deployment $Frozen "buildMatrix deployment $Base"
    if ($Type -cne 'Editor') {
        $Package = $null
        $PackageArchive = Join-Path $Root "cook-package/$Config/archive/$($Spec.archiveName)"
        foreach ($Step in $Cook, $Startup) {
            $Kind = $Step.step
            $ChildName = if ($Kind -ceq 'cookPackage') { "cook-package/$Config/cook-package-evidence.json" } else { "startup/$Config/startup-evidence.json" }
            $Proof = $Step.provenance
            Assert-ReviewFields $Step @{ report = $ChildName; status = 'Passed' } $Kind
            Assert-ReviewFields $Proof @{ kind = $Kind; report = $ChildName; sourceRevision = $SourceRevision; manifestSha256 = $ManifestHash; librarySha256 = $Hash } $Kind
            Assert-ReviewFields $Proof.verification @{ verified = $true; reportedStatus = 'Passed' } $Kind
            if ($Proof.verification.problems -isnot [array] -or $Proof.verification.problems.Length) { throw "$Kind provenance problems" }
            $ChildFile = Get-ReviewFile $Root $ChildName
            Assert-ReviewHash $ChildFile $Proof.reportSha256
            $Child = Read-ReviewJson $ChildFile
            Assert-ReviewFields $Child @{
                target = $Row.target; platform = $Row.platform; targetType = $Type; configuration = $Config
                architecture = $Row.architecture; targetTriple = $Spec.targetTriple; module = $Spec.module; projectName = $Spec.projectName
                $Kind = 'Passed'; manifestSha256 = $ManifestHash; librarySha256 = $Hash
            } $ChildName
            foreach ($Reported in $Proof.manifestIdentity, $Child.manifestIdentity) {
                Assert-ReviewFields $Reported $Identity $Kind
                Assert-ReviewList $Reported.features $Manifest.identity.features "$Kind.features"
            }
            # Both children name the Cook archive, but report artifact paths
            # relative to their own output directory (including Mac bundles).
            Assert-ReviewPath $Child.archiveDirectory $PackageArchive "$Kind.archiveDirectory"
            $Output = Split-Path -Parent $ChildFile
            $Archive = if ($Kind -ceq 'cookPackage') { $PackageArchive } else { Join-Path $Output 'archive' }
            $Layout = Get-RurealReleaseArchiveLayout $Archive $Spec
            $null = Get-ReviewFile $Layout.project "$($Spec.runtimeRelative)/$ManifestName"
            $null = Get-ReviewFile $Layout.project "$($Spec.runtimeRelative)/$Library"
            $Actual = Get-RurealReleaseDeployment $Layout.project $Spec -Archive
            Assert-ReviewFields $Actual $Digests $ChildName
            $Actual.executable = $Layout.executable
            foreach ($Asset in 'executable', 'library', 'manifest') {
                $Relative = [IO.Path]::GetRelativePath($Output, $Actual[$Asset]).Replace('\', '/')
                foreach ($Report in $Proof, $Child) {
                    if ($Report[$Asset] -isnot [string] -or $Report[$Asset].Replace('\', '/') -cne $Relative) { throw "Wrong $Asset path: $ChildName" }
                }
            }
            $Exe = Get-ReviewFile $Output ([IO.Path]::GetRelativePath($Output, $Layout.executable))
            Assert-ReviewHash $Exe $Cook.provenance.executableSha256
            foreach ($Report in $Proof, $Child) { Assert-ReviewFields $Report @{ executableSha256 = $Cook.provenance.executableSha256 } $Kind }
            if ($Kind -ceq 'cookPackage') {
                $Package = $ChildFile
                Assert-ReviewEngine $Child.engineVersion
                # Cook re-reads the live deployment before -nobuild; only UBT owns capture.
                Assert-ReviewDeployment $Child.buildDeployment $Frozen 'Cook deployment'
                Assert-ReviewPath $Proof.archiveDirectory $PackageArchive 'Cook archive'
                Assert-ReviewFields $Child @{ uatExitCode = 0L; uatLog = 'uat.log'; project = $Pipeline.project; engineRoot = $Pipeline.engineRoot } $ChildName
                Assert-ReviewFields $Proof.buildRow @{ target = $Row.target; targetType = $Type; platform = $Row.platform; architecture = $Row.architecture;
                    configuration = $Config; targetTriple = $Spec.targetTriple; evidence = $Row.evidence; receiptSha256 = $Frozen.receiptSha256
                    status = 'Passed'; logSha256 = $Row.provenance.logSha256 } $Kind
                Assert-ReviewFields $Proof @{ uatExitCode = 0L; uatLog = "cook-package/$Config/uat.log" } $Kind
                Assert-ReviewHash (Get-ReviewFile $Root $Proof.uatLog) $Proof.uatLogSha256
            } else {
                Assert-ReviewPath $Child.packageReport $Package 'startup package report'
                if ($Child.processId -isnot [long] -or $Child.processId -le 0) { throw 'Missing startup processId' }
                Assert-ReviewFields $Child @{ packageReportVerified = $true; packageReportSha256 = $Cook.provenance.reportSha256 } $Kind
                Assert-ReviewFields $Proof @{ processId = $Child.processId; packageReport = $Cook.report; packageReportVerified = $true; packageReportSha256 = $Cook.provenance.reportSha256 } $Kind
                foreach ($Report in $Proof, $Child) { Assert-ReviewPath $Report.loadedLibraryPath $Actual.library 'loaded library' }
                $Entry = [IO.Path]::GetRelativePath($Output, $Layout.project).Replace('\', '/') + '/Saved/RurealLoadProbe.txt'
                $Paths = @{ entryProbe = $Entry; hostStartup = 'user/Saved/Rureal/Startup.txt' }
                foreach ($Receipt in $Paths.Keys) {
                    if ($Child[$Receipt].Replace('\', '/') -cne $Paths[$Receipt]) { throw "Wrong startup receipt: $Receipt" }
                    $Name = "startup/$Config/" + $Paths[$Receipt]
                    Assert-ReviewFields $Proof @{ $Receipt = $Name } $Kind
                    Assert-ReviewHash (Get-ReviewFile $Root $Name) $Proof["${Receipt}Sha256"]
                }
                $Requested = $Pipeline.provenance.contentProbe.requested
                if ($Requested -isnot [bool]) { throw 'Invalid content probe request' }
                $Status = if ($Requested) { 'Passed' } else { 'NotRun' }
                foreach ($Record in $Step, $Child) { Assert-ReviewFields $Record @{ contentProbe = $Status } $Kind }
                $Probe = $Proof.contentProbe
                Assert-ReviewFields $Probe @{ requested = $Requested; status = $Status; reportedStatus = $Status } $Kind
                if ($Requested) {
                    Assert-ReviewFields $Probe @{ runId = $Pipeline.provenance.contentProbe.runIds[$Config]; phase = $Pipeline.provenance.contentProbe.phase } $Kind
                    if ($Type -cne 'Game' -or $Probe.phase -isnot [string] -or $Probe.phase -notin 'baseline','rename','delete') { throw 'Unexpected content probe target or phase' }
                    Assert-ReviewFields $Child @{ contentProbeRunId = $Probe.runId; contentProbePhase = $Probe.phase } $Kind
                    if ($Probe.runId -isnot [string] -or $Probe.runId -cnotmatch '\A(?!0{32}\z)[a-f0-9]{32}\z' -or !$ProbeIds.Add($Probe.runId)) { throw 'Invalid content probe ID' }
                    $ProbePath = "user/Saved/Rureal/PackagedContentProbe/$($Probe.runId.ToUpperInvariant()).txt"
                    if ($Child.contentProbeReceipt.Replace('\', '/') -cne $ProbePath) { throw 'Wrong content probe receipt' }
                    Assert-ReviewFields $Probe @{ receipt = "startup/$Config/$ProbePath" } $Kind
                    Assert-ReviewHash (Get-ReviewFile $Root $Probe.receipt) $Probe.receiptSha256
                } elseif ($Probe.runId -or $Probe.phase -or $Probe.receipt -or $Probe.receiptSha256 -or
                    $Child.contentProbeRunId -or $Child.contentProbePhase -or $Child.contentProbeReceipt -or
                    $Pipeline.provenance.contentProbe.runIds[$Config] -or $Pipeline.provenance.contentProbe.phase) {
                    throw 'Unrequested content probe has evidence'
                }
            }
        }
    }
    [ordered] @{
        ids = @('M5-01', 'M5-03', 'M5-05'); target = $Row.target; targetType = $Type; configuration = $Config; identity = $Manifest.identity
        buildLog = $Row.evidence; receipt = $TargetReceipt; receiptSha256 = $Frozen.receiptSha256
        snapshot = $Reflection; snapshotIdentity = $SnapshotIdentity; capture = $Deployment.capture
        cargo = $Cargo; library = $Library; libraryPath = $Deployment.library
        runtimeRelative = $Spec.runtimeRelative; declaredStatus = $Spec.status
        manifest = $File; manifestSha256 = $ManifestHash; librarySha256 = $Hash
        cookPackage = if ($Cook) { $Cook.report }; coldStart = if ($Startup) { $Startup.report }
        contentProbe = if ($Startup) { $Startup.contentProbe }
    }
}

function Get-DeliveryLinks($PipelineHash, $Selection) {
    Assert-ReviewText $SourceRevision 'source revision'
    $File = Get-ReviewFile $Root 'release-pipeline-evidence.json'
    Assert-ReviewHash $File $PipelineHash
    $Pipeline = Read-ReviewJson $File
    Assert-ReviewEngine $Pipeline.engineVersion
    $ProbeIds = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $Platform = $Selection.platform
    $Arch = $Selection.architecture
    $Role = $Selection.targetType
    Assert-ReviewFields $Pipeline @{ result = 'Passed'; schemaVersion = 3L; projectName = $Selection.projectName; module = $Selection.module
        target = $Selection.target; targetType = $Role; targetTriple = $Selection.targetTriple
        sourceRevision = $SourceRevision; platform = $Platform; architecture = $Arch; cleanBuildVerified = $true } 'pipeline'
    Assert-ReviewPath $Pipeline.outputDirectory $Root 'pipeline output'
    Assert-ReviewFields $Pipeline.host @{ targetPlatform = $Platform; architecture = $Arch } 'native startup host'
    $Clean = $Pipeline.cleanBuild
    Assert-ReviewFields $Clean @{ status = 'Passed'; report = 'build/release-evidence.json'; reportedVerified = $true } 'cleanBuild'
    if ($Clean.provenanceProblems -isnot [array] -or $Clean.provenanceProblems.Length) { throw 'Clean build provenance problems' }
    Assert-ReviewFields $Pipeline.provenance @{ kind = 'releasePipeline'; sourceRevision = $SourceRevision } 'provenance'
    Assert-ReviewFields $Pipeline.provenance.build @{ report = $Clean.report; reportSha256 = $Clean.reportSha256; verified = $true; inputsClean = $true } 'build provenance'
    $BuildFile = Get-ReviewFile $Root $Clean.report
    Assert-ReviewHash $BuildFile $Clean.reportSha256
    $Build = Read-ReviewJson $BuildFile
    Assert-ReviewEngine $Build.engineVersion
    if (![IO.Path]::IsPathFullyQualified($Pipeline.project) -or [IO.Path]::GetFileName($Pipeline.project) -cne "$($Selection.projectName).uproject") { throw 'Wrong pipeline project' }
    $ProjectDir = [IO.Path]::GetDirectoryName($Pipeline.project)
    Assert-ReviewPath $Pipeline.pluginRoot ([IO.Path]::Combine($ProjectDir, 'Plugins/Rureal')) 'pipeline plugin'
    Assert-ReviewPath $Build.reviewDirectory (Join-Path $Root 'review') 'UBT reviewDirectory'
    Assert-ReviewFields $Build.host @{ targetPlatform = $Platform; architecture = $Arch } 'UBT host'
    Assert-ReviewFields $Build @{ project = $Pipeline.project; projectName = $Pipeline.projectName; pluginRoot = $Pipeline.pluginRoot; engineRoot = $Pipeline.engineRoot;
        platform = $Platform; architecture = $Arch; module = $Selection.module; sourceRevision = $SourceRevision; cleanBuildVerified = $true } 'UBT'
    foreach ($Observation in $Clean, $Build.cleanBuild) {
        # The v3 composer stringifies the child's UTC timestamp on some PS versions.
        Assert-ReviewText $Observation.observedAtUtc 'clean input observation'
        Assert-ReviewFields $Observation @{ inputsClean = $true; verified = $true } 'cleanBuild'
        $Roots = Get-ReviewIndex $Observation.roots 'name' 4
        foreach ($Dir in 'Intermediate', 'Binaries') {
            foreach ($Scope in 'project', 'plugin') {
                $Parent = if ($Scope -eq 'project') { $ProjectDir } else { $Pipeline.pluginRoot }
                $InputRoot = $Roots["$Scope.$Dir"]
                Assert-ReviewFields $InputRoot @{ name = "$Scope.$Dir"; clean = $true; entryCount = 0L; error = $null } "$Scope.$Dir"
                Assert-ReviewPath $InputRoot.path ([IO.Path]::Combine($Parent, $Dir)) "$Scope.$Dir"
            }
        }
    }
    # Use the declaration only for expected combinations, never as evidence.
    $Expected = @(Get-RurealReleaseTargetMatrix | Where-Object {
        $_.platform -ceq $Platform -and $_.architecture -ceq $Arch -and $_.targetType -cin 'Editor', $Role
    })
    $Types = @($Expected.targetType | Sort-Object -Unique)
    $Configs = @($Expected.configuration | Sort-Object -Unique)
    if ($Pipeline.configurations -isnot [array] -or $Build.targetTypes -isnot [array] -or
        $Pipeline.configurations.Count -ne $Configs.Count -or $Build.targetTypes.Count -ne $Types.Count) {
        throw 'Incomplete declared pipeline scope'
    }
    foreach ($Value in $Configs) {
        if ($Pipeline.configurations -cnotcontains $Value) { throw "Missing pipeline configuration: $Value" }
    }
    foreach ($Value in $Types) {
        if ($Build.targetTypes -cnotcontains $Value) { throw "Missing UBT target type: $Value" }
    }
    $Matrix = Get-ReviewIndex $Pipeline.buildMatrix 'targetType' $Expected.Count -ByConfiguration
    $Ubt = Get-ReviewIndex $Build.matrix 'targetType' $Expected.Count -ByConfiguration
    $Targets = Get-ReviewIndex $Build.targets 'targetType' $Expected.Count -ByConfiguration
    $Steps = Get-ReviewIndex $Pipeline.rows 'step' (2 * $Configs.Count) -ByConfiguration
    foreach ($Declared in $Expected) {
        $Type = $Declared.targetType
        $Config = $Declared.configuration
        $Key = "$Type|$Config"
        $Spec = Get-RurealReleaseTarget $Pipeline.projectName $Platform $Arch $Type $Config $Build.module
        $Target = $Spec.target
        $Identity = @{ target = $Target; targetType = $Type; configuration = $Config; platform = $Platform; architecture = $Arch; targetTriple = $Spec.targetTriple }
        $Row = $Matrix[$Key]
        # NotRun is a historical declaration, not this run's measured status.
        $Status = if ($Declared.status -ceq 'Unsupported') { 'Unsupported' } else { 'Passed' }
        foreach ($Record in $Row, $Ubt[$Key], $Targets[$Key]) { Assert-ReviewFields $Record $Identity $Key }
        foreach ($Record in $Row, $Ubt[$Key]) { Assert-ReviewFields $Record @{ status = $Status } $Key }
        $Proof = $Row.provenance
        Assert-ReviewFields $Targets[$Key] @{ buildStatus = $Status } $Key
        Assert-ReviewFields $Proof @{ kind = 'ubtBuild'; sourceRevision = $SourceRevision; report = $Clean.report; reportSha256 = $Clean.reportSha256 } $Key
        Assert-ReviewEngine $Proof.engineVersion
        Assert-ReviewFields $Proof.cleanBuild @{ inputsClean = $true; verified = $true } $Key
        Assert-ReviewFields $Proof.verification @{ verified = $true } $Key
        if ($Proof.verification.problems -isnot [array] -or $Proof.verification.problems.Length) { throw "Build provenance problems: $Key" }
        if ($Status -ceq 'Unsupported') {
            Assert-ReviewFields $Row @{ evidence = $null } $Key
            Assert-ReviewFields $Proof @{ exitCode = $null; deployment = $null; log = $null; logSha256 = $null } $Key
            Assert-ReviewFields $Ubt[$Key] @{ exitCode = $null; evidence = $null; buildLogSha256 = $null; sourceRevision = $SourceRevision } $Key
            Assert-ReviewFields $Targets[$Key] @{ exitCode = $null; deployment = $null; buildLog = $null; buildLogSha256 = $null } $Key
            continue
        }
        $Log = "$Platform-$Target-$Config.log"
        Assert-ReviewFields $Proof @{ exitCode = 0L; log = "build/$Log" } $Key
        $Arguments = $Targets[$Key].buildArguments
        if ($Arguments -isnot [array] -or $Arguments.Length -lt 4 -or $Arguments[0] -cne $Target -or $Arguments[1] -cne $Platform -or
            $Arguments[2] -cne $Config -or "-Architecture=$($Spec.ueArchitecture)" -cnotin $Arguments) { throw "Wrong UBT arguments: $Key" }
        Assert-ReviewList $Proof.buildArguments $Arguments "$Key buildArguments"
        Assert-ReviewList $Ubt[$Key].buildArguments $Arguments "$Key buildArguments"
        Assert-ReviewFields $Row @{ evidence = $Proof.log } $Key
        Assert-ReviewFields $Ubt[$Key] @{ evidence = $Log; sourceRevision = $SourceRevision; exitCode = 0L; buildLogSha256 = $Proof.logSha256 } $Key
        Assert-ReviewFields $Targets[$Key] @{ buildLog = $Log; exitCode = 0L; buildLogSha256 = $Proof.logSha256 } $Key
        Assert-ReviewHash (Get-ReviewFile $Root $Row.evidence) $Proof.logSha256
        if ($Type -ceq 'Editor') {
            Get-TargetLinks $Row $Spec $Targets[$Key].deployment $null $null
        } else {
            foreach ($Step in 'cookPackage', 'coldStart') {
                Assert-ReviewFields $Steps["$Step|$Config"] ($Identity + @{ step = $Step }) $Step
            }
            Get-TargetLinks $Row $Spec $Targets[$Key].deployment $Steps["cookPackage|$Config"] $Steps["coldStart|$Config"]
        }
    }
}
