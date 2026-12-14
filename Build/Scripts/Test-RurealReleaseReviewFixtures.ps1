#Requires -Version 7.0
<#
.SYNOPSIS
    Synthetic M6-06 reader regressions. No UE, Cargo, Git or existing evidence.
.DESCRIPTION
    Uses a fresh private temp tree, including text stand-ins for binaries. Only
    exercises the offline reader; never use these samples as release evidence.
#>
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseTargetDeployment.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseContract.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseReviewAlignment.ps1')
$Entry = Join-Path $PSScriptRoot 'Test-RurealReleaseReview.ps1'
$Inventory = & $Entry -InventoryOnly
$Scratch = Join-Path ([IO.Path]::GetTempPath()) ('RurealReleaseReview-' + [guid]::NewGuid().ToString('N'))
$SourceRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$Versions = Get-ReleaseVersions { param($File) [IO.File]::ReadAllText((Join-Path $SourceRoot $File)) }
$Summary = foreach ($Field in $Versions.Keys) { "$Field=$($Versions[$Field])" }
$Revision = 'fixture-only'
$Engine = "$script:RurealCertifiedEngineVersion.0-123++Fixture"
function Write-Sample([string] $Name, [string] $Text, [string] $BaseDir = $Root) {
    $Path = Join-Path $BaseDir $Name
    $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Path))
    [IO.File]::WriteAllText($Path, $Text)
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}
function Write-Record($Name, $Data, [string] $BaseDir = $Root) { Write-Sample $Name (ConvertTo-Json -InputObject $Data -Depth 16) $BaseDir }
function Assert-Rejected([string] $Reason, [scriptblock] $Action) {
    try { $null = & $Action } catch {
        if ($_.Exception.Message -notmatch $Reason) { throw }
        return
    }
    throw "Reader accepted invalid sample: $Reason"
}
function New-Log($Cases) {
    $Lines = @("LogRureal: Rureal module loaded: $($Common.module) ($EditorImage).")
    foreach ($Case in $Cases) {
        $Lines += "LogAutomationController: Test Started. Name={sample} Path={$Case}"
        $Lines += "LogAutomationController: Test Completed. Result={Success} Name={sample} Path={$Case}"
    }
    $Lines += "LogAutomationCommandLine: ...Automation Test Queue Empty $($Cases.Count) tests performed."
    $Lines -join "`n"
}

# Miniature reference set catches a dropped item even when replaced one-for-one.
$Checklist = @('## 边界情况全集（核对清单）', '### Example', '- [ ] first', '- [x] second')
$Lines = @('| UE 能力 | 清单 ID | 候选夹具 | 策略 | 导出 / IR | 发射 | 编译 | 行为验证 |',
    ('|' + (' --- |' * 8)), '| one | `M4-02` | a | b | c | d | e | f |', '',
    '| 领域 | UnrealSharp 清单项 | 清单 ID | Rureal 去向与证据 |', ('|' + (' --- |' * 4)),
    '| Example | first | `M4-02` | **待实现（无证据）。** 仍开放。 |',
    '| Example | second | `M4-02` | **排除（设计约束）。** 无托管运行时。 |')
$Roadmap = '- [ ] `M4-02` example'
$Sample = Get-ReviewAlignment $Lines $Checklist $Roadmap
if ($Sample.openCount -ne 1 -or $Sample.differences.Count -ne 2) { throw 'Lost unresolved difference' }
Assert-Rejected 'Missing alignment' { Get-ReviewAlignment $Lines[0..6] $Checklist $Roadmap }
Assert-Rejected 'Duplicate' { Get-ReviewAlignment ($Lines -replace 'second', 'first') $Checklist $Roadmap }
Assert-Rejected 'exclusion' { Get-ReviewAlignment ($Lines -replace '待实现', '排除') $Checklist $Roadmap }
Assert-Rejected 'support' { Get-ReviewAlignment ($Lines -replace '待实现', '支持') $Checklist $Roadmap }
Assert-Rejected 'Invalid trace' { Get-ReviewAlignment ($Lines -replace 'M4-02', 'M9-99') $Checklist $Roadmap }

function Invoke-ReviewScenario($Role, $Platform, $Arch, [switch] $WithProbe) {
    $Label = "$Role-$Platform-$Arch-$WithProbe"
    $Root = Join-Path $Scratch "evidence-$Label"
    $Project = Join-Path $Scratch "input-$Label"
    $Options = @{ EvidenceDirectory = $Root; SourceRevision = $Revision; EngineBuild = $Engine }
    $ProjectName = 'RurealTemplate'; $Module = 'rureal_template'
    if ($Role -ne 'Game') {
        $ProjectName = 'SampleProject'; $Module = 'sample-module'
        $Options += @{ TargetType = $Role; Platform = $Platform; Architecture = $Arch; ProjectName = $ProjectName; Module = $Module }
    }
    $Selected = Get-RurealReleaseTarget $ProjectName $Platform $Arch $Role 'Development' $Module
    $Plugin = Join-Path $Project 'Plugins/Rureal'
    $Roots = @(foreach ($Dir in 'Intermediate', 'Binaries') {
        foreach ($Scope in 'project', 'plugin') {
            $Base = if ($Scope -eq 'project') { $Project } else { $Plugin }
            @{ name = "$Scope.$Dir"; path = (Join-Path $Base $Dir); clean = $true; error = $null; entryCount = 0 }
        }
    })
    $Series = $script:RurealCertifiedEngineVersion.Split('.')
    $Common = @{
        project = (Join-Path $Project "$ProjectName.uproject"); projectName = $ProjectName; pluginRoot = $Plugin; module = $Module
        sourceRevision = $Revision; platform = $Platform; architecture = $Arch
        host = @{ targetPlatform = $Platform; architecture = $Arch }
        engineRoot = (Join-Path $Root 'Engine'); cleanBuildVerified = $true
        engineVersion = @{ MajorVersion = [int] $Series[0]; MinorVersion = [int] $Series[1]; PatchVersion = 0; Changelist = 123; BranchName = '++Fixture' }
    }
    $Clean = @{ inputsClean = $true; verified = $true; roots = $Roots; observedAtUtc = '2026-01-01T00:00:00Z' }
    $Build = $Common + @{ cleanBuild = $Clean; reviewDirectory = (Join-Path $Root 'review'); targetTypes = @('Editor',$Role); matrix = @(); targets = @() }
    $Pipeline = $Common + @{ schemaVersion = 3; outputDirectory = $Root; result = 'Passed'; configurations = @('Development','Shipping'); buildMatrix = @(); rows = @()
        target = $Selected.target; targetType = $Role; targetTriple = $Selected.targetTriple }
    $Request = @{ requested = [bool] $WithProbe; phase = $null; runIds = @{ Development = $null; Shipping = $null } }
    if ($WithProbe) { $Request.phase = 'rename'; $Request.runIds = @{ Development = 'a' * 32; Shipping = 'b' * 32 } }
    $BuildReport = 'build/release-evidence.json'
    $Verify = @{ verified = $true; problems = @() }
    $Runtime = "$ProjectName/$($Selected.runtimeRelative)"
    foreach ($Declared in Get-RurealReleaseTargetMatrix) {
        if ($Declared.platform -ne $Common.platform -or $Declared.architecture -ne $Common.architecture -or
            $Declared.targetType -notin 'Editor', $Role) { continue }
        $Type = $Declared.targetType; $Config = $Declared.configuration
        $Spec = Get-RurealReleaseTarget $Common.projectName $Common.platform $Common.architecture $Type $Config $Build.module
        $Target = $Spec.target
        $Key = @{ target = $Target; targetType = $Type; configuration = $Config; platform = $Common.platform; architecture = $Common.architecture; targetTriple = $Spec.targetTriple }
        $Status = if ($Declared.status -ceq 'Unsupported') { 'Unsupported' } else { 'Passed' }
        $Row = $Key + @{ status = $Status }
        $ArgsUBT = @($Target, $Platform, $Config, "-Architecture=$($Spec.ueArchitecture)", "-Project=$($Common.project)", '-WaitMutex')
        $Ubt = @{ exitCode = $null; buildLogSha256 = $null; buildArguments = $ArgsUBT }
        $BuildProof = @{ kind = 'ubtBuild'; verification = $Verify; cleanBuild = $Clean; engineVersion = $Common.engineVersion
            sourceRevision = $Revision; report = $BuildReport; buildArguments = $ArgsUBT; deployment = $null; exitCode = $null; log = $null; logSha256 = $null }
        if ($Status -ceq 'Unsupported') {
            $Pipeline.buildMatrix += $Row + @{ evidence = $null; provenance = $BuildProof }
            $Build.matrix += $Row + $Ubt + @{ evidence = $null; sourceRevision = $Revision }
            $Build.targets += $Key + $Ubt + @{ buildStatus = $Status; deployment = $null; buildLog = $null }
            continue
        }
        $Base = "$Type-$Config"
        $CargoName = "$($Spec.libraryStem).$($Spec.libraryExtension)"
        $CargoPath = "Intermediate/Rureal/Cargo/$Target/$Type/$Config/$($Spec.targetTriple)/$($Spec.profile)/$CargoName"
        $Hash = Write-Sample $CargoPath "synthetic $Base" $Project
        $Dll = "$($Spec.libraryStem)-$($Hash.Substring(0,16)).$($Spec.libraryExtension)"
        $Reflection = 'Intermediate/Rureal/Reflection'
        if ($WithProbe) { $Reflection += "/Targets/$Platform/$Arch/$Target/$Config/$Type" }
        $Shard = Write-Record "$Reflection/one.rureal.json" @{ schemaVersion = [int] $Versions['reflection-schema']; irVersion = [int] $Versions['reflection-ir']; sample = $Base } $Project
        $Schema = 'sha256:' + (Write-Sample "$Base.aggregate" "one.rureal.json`0sha256:$Shard`n" $Project)
        $Features = @(); if ($Type -eq 'Editor') { $Features = @('default') }
        $Identity = @{ module = $Module; targetName = $Target; platform = $Key.platform; arch = $Key.architecture; targetType = $Type
            configuration = $Config; profile = $Spec.profile; ueBuildId = "fixture-$Target"; schemaHash = $Schema; features = $Features; targetTriple = $Spec.targetTriple }
        $Manifest = @{ schemaVersion = 2; dependencies = @(); identity = $Identity; name = $Identity.module; library = $Dll; libraryHash = "sha256:$Hash"
            schema = @{ hash = $Schema; shards = @(@{ name = 'one.rureal.json'; hash = "sha256:$Shard" }) } }
        $Name = $Spec.manifestName
        if ($WithProbe) {
            $Published = @{ identity = $Identity + @{}; shards = $Manifest.schema.shards }
            $Published.identity.arch = $Spec.ueArchitecture
            $null = Write-Record "$Reflection/RurealSchema.json" $Published $Project
        }
        $Dir = $Spec.runtimeRelative
        $ManifestHash = Write-Record "$Dir/$Name" $Manifest $Project
        $null = Write-Sample "$Dir/$Dll" "synthetic $Base" $Project
        $Receipt = @{ TargetName = $Target; TargetType = $Type; Platform = $Spec.platform; Configuration = $Config; Architecture = $Spec.ueArchitecture
            Version = @{ BuildId = $Identity.ueBuildId }; RuntimeDependencies = @(foreach ($Asset in $Name, $Dll) {
                @{ Path = '$(ProjectDir)/' + $Spec.runtimeRelative + '/' + $Asset; Type = 'NonUFS' }
            }) }
        $null = Write-Record "Binaries/$Platform/$($Spec.receiptName)" $Receipt $Project
        # Use the producer rather than a second description of capture paths.
        $Deployment = Get-RurealReleaseDeployment $Project $Spec
        $Deployment.capture = Save-RurealReleaseTargetCapture $Project $Build.reviewDirectory $Spec $Deployment
        $Log = "$Platform-$Target-$Config.log"
        $LogHash = Write-Sample "build/$Log" "synthetic UBT $Base"
        $Ubt.exitCode = 0; $Ubt.buildLogSha256 = $LogHash
        $Build.matrix += $Row + $Ubt + @{ evidence = $Log; sourceRevision = $Revision }
        $Build.targets += $Key + $Ubt + @{ buildLog = $Log; buildStatus = 'Passed'; deployment = $Deployment }
        $BuildProof.deployment = $Deployment; $BuildProof.exitCode = 0
        $BuildProof.log = "build/$Log"; $BuildProof.logSha256 = $LogHash
        $Pipeline.buildMatrix += $Row + @{ evidence = "build/$Log"; provenance = $BuildProof }
        if ($Type -eq 'Editor') { $EditorImage = $Deployment.library; $EditorManifest = $ManifestHash; $EditorTarget = $Target; continue }

        $CookPath = "cook-package/$Config/cook-package-evidence.json"
        $StartupPath = "startup/$Config/startup-evidence.json"
        $Archive = "archive/$($Spec.archiveName)"
        $SourceArchive = Join-Path $Root "cook-package/$Config/$Archive"
        $Binary = "$ProjectName/Binaries/$Platform/$($Spec.binaryName)"
        $ExeHash = Write-Sample "cook-package/$Config/$Archive/$Binary" "exe $Base"
        $null = Write-Record "cook-package/$Config/$Archive/$Runtime/$Name" $Manifest
        $null = Write-Sample "cook-package/$Config/$Archive/$Runtime/$Dll" "synthetic $Base"
        $Artifacts = @{ manifestIdentity = $Identity; manifestSha256 = $ManifestHash; librarySha256 = $Hash; executableSha256 = $ExeHash }
        $ChildKey = $Key + @{ module = $Module; projectName = $ProjectName; archiveDirectory = $SourceArchive }
        $CookFiles = $Artifacts + @{ manifest = "$Archive/$Runtime/$Name"; library = "$Archive/$Runtime/$Dll"; executable = "$Archive/$Binary" }
        $CookHash = Write-Record $CookPath ($ChildKey + $CookFiles + @{ cookPackage = 'Passed'; uatExitCode = 0; uatLog = 'uat.log'
            buildDeployment = Get-RurealReleaseDeployment $Project $Spec
            project = $Common.project; engineRoot = $Common.engineRoot; engineVersion = $Common.engineVersion })
        $Proof = @{ sourceRevision = $Revision; verification = $Verify + @{ reportedStatus = 'Passed' } }
        $Pipeline.rows += $Row + @{ step = 'cookPackage'; report = $CookPath; provenance = $Proof + $CookFiles + @{
            kind = 'cookPackage'; report = $CookPath; reportSha256 = $CookHash; archiveDirectory = $SourceArchive
            buildRow = $Row + @{ logSha256 = $LogHash; evidence = $BuildProof.log; receiptSha256 = $Deployment.receiptSha256 }
            uatExitCode = 0; uatLog = "cook-package/$Config/uat.log"; uatLogSha256 = Write-Sample "cook-package/$Config/uat.log" 'uat' } }
        $Copy = "startup/$Config/archive/$Runtime"
        $null = Write-Record "$Copy/$Name" $Manifest
        $null = Write-Sample "$Copy/$Dll" "synthetic $Base"
        $null = Write-Sample "startup/$Config/archive/$Binary" "exe $Base"
        $Copied = $Artifacts + @{ library = "archive/$Runtime/$Dll"; manifest = "archive/$Runtime/$Name"; loadedLibraryPath = (Join-Path $Root "$Copy/$Dll")
            packageReportVerified = $true; packageReportSha256 = $CookHash; processId = 1234; executable = "archive/$Binary" }
        $ProbeStatus = if ($WithProbe) { 'Passed' } else { 'NotRun' }
        $Probe = @{ requested = [bool] $WithProbe; status = $ProbeStatus; reportedStatus = $ProbeStatus; phase = $Request.phase
            runId = $Request.runIds[$Config]; receipt = $null; receiptSha256 = $null }
        $Startup = $ChildKey + $Copied + @{ coldStart = 'Passed'; contentProbe = $ProbeStatus; packageReport = (Join-Path $Root $CookPath)
            entryProbe = "archive/$ProjectName/Saved/RurealLoadProbe.txt"; hostStartup = 'user/Saved/Rureal/Startup.txt'
            contentProbeRunId = [string] $Probe.runId; contentProbePhase = [string] $Probe.phase; contentProbeReceipt = $null }
        if ($WithProbe) {
            $Startup.contentProbeReceipt = "user/Saved/Rureal/PackagedContentProbe/$($Probe.runId.ToUpperInvariant()).txt"
            $Probe.receipt = "startup/$Config/" + $Startup.contentProbeReceipt
            $Probe.receiptSha256 = Write-Sample $Probe.receipt "fixture $Config"
        }
        $Link = $Proof + $Copied + @{ kind = 'coldStart'; report = $StartupPath; reportSha256 = Write-Record $StartupPath $Startup
            packageReport = $CookPath; contentProbe = $Probe }
        foreach ($Receipt in 'entryProbe', 'hostStartup') {
            $Link[$Receipt] = "startup/$Config/" + $Startup[$Receipt]
            $Link["${Receipt}Sha256"] = Write-Sample $Link[$Receipt] $Receipt
        }
        $Pipeline.rows += $Row + @{ step = 'coldStart'; contentProbe = $ProbeStatus; report = $StartupPath; provenance = $Link }
    }
    $Pipeline.cleanBuild = $Clean + @{ status = 'Passed'; report = $BuildReport; reportedVerified = $true; provenanceProblems = @() }
    $Pipeline.provenance = @{ kind = 'releasePipeline'; sourceRevision = $Revision; build = $Pipeline.cleanBuild; contentProbe = $Request }

    $Round = @{ status = 'Reviewed'; exitCode = 0; target = $EditorTarget; configuration = 'Development'; editorManifestSha256 = $EditorManifest
        sourceRevision = $Revision; engineBuild = $Engine }
    $Behavior = New-Log $Inventory.requiredBehavior
    $Review = @{
        trace = $Round + @{ reviewId = 'trace'; command = 'synthetic trace'; rows = @() }
        behavior = $Round + @{ reviewId = 'behavior'; command = 'synthetic behavior'; logSha256 = Write-Sample 'review/behavior.log' $Behavior }
        delivery = $Round + @{ reviewId = 'delivery'; command = 'synthetic delivery'; logSha256 = Write-Sample 'review/abi.log' (New-Log $Inventory.requiredAbi); checks = @() }
    }
    $i = 0
    foreach ($Candidate in $Inventory.candidates.Keys) {
        $i++
        $Origin = if ($i % 2) { 'UHT' } else { 'Macro' }
        $File = if ($Origin -eq 'UHT') { "$i.h" } else { "$i.rs" }
        $null = Write-Sample "review/declarations/$File" "decl$i"
        $null = Write-Sample "review/generated/$i.rs" "code$i"
        $Review.trace.rows += @{ candidate = $Candidate; status = 'Reviewed'; member = "/Script/Sample.Type.F$i fn()"; origin = $Origin
            declaration = "$File#decl$i"; generated = "$i.rs#code$i"; marshal = 'Source/Rureal/Private/Types/RsFunction.cpp#DispatchRust' }
    }
    foreach ($Pair in @{ worktree = 'ExpectedOnly'; legacy = 'Removed'; switches = 'Removed'; clean = 'Empty'; versions = 'Reviewed' }.GetEnumerator()) {
        $Name = $Pair.Key
        $Check = @{ kind = $Name; status = $Pair.Value; command = 'synthetic only'; exitCode = 0 }
        $File = "$Name.log"
        $Text = switch ($Name) {
            versions { "Release declarations: $($Summary -join ', '); 1 bindings; 1 tracked paths.`nSource/index precheck only. No build, runtime or target evidence collected." }
            worktree { $Check.expectedPaths = @('Source/Sample.cpp'); "## fixture`n M Source/Sample.cpp" }
            clean { "Saved/Cooked`t0`nSaved/StagedBuilds`t0`nRust/target`t0`nPlugins/Rureal/Rust/target`t0" }
            default { $File = "$Name.diff"; "--- a/Source/Sample.cpp`n+++ b/Source/Sample.cpp`n@@ -1 +0,0 @@`n-$Name" }
        }
        $Anchor = if ($Name -in 'worktree','versions') { $Text.Split("`n")[0] } else { $Text.Split("`n")[-1] }
        $Check.evidence = $File + '#' + $Anchor
        $Check.sha256 = Write-Sample "review/$File" $Text
        $Review.delivery.checks += $Check
    }
    $SavedBuild = ConvertTo-Json $Build -Depth 8
    $SavedPipeline = ConvertTo-Json $Pipeline -Depth 12
    $SavedReview = ConvertTo-Json $Review -Depth 16
    function Invoke-Sample([scriptblock] $Change) {
        $B = ConvertFrom-Json $SavedBuild -AsHashtable
        $P = ConvertFrom-Json $SavedPipeline -AsHashtable
        $R = ConvertFrom-Json $SavedReview -AsHashtable
        & $Change
        # Re-seal the chain so a swapped row cannot fail merely on a stale digest.
        $BuildHash = Write-Record $BuildReport $B
        $P.cleanBuild.reportSha256 = $BuildHash
        $P.provenance.build.reportSha256 = $BuildHash
        foreach ($BuildRow in $P.buildMatrix) { $BuildRow.provenance.reportSha256 = $BuildHash }
        $R.pipelineSha256 = Write-Record 'release-pipeline-evidence.json' $P
        $null = Write-Record 'release-review.json' $R
        & $Entry @Options
    }
    $Result = Invoke-Sample {}
    if ($Result.result -cne 'EvidenceLinked' -or $Result.releaseDecision -cne 'NotEvaluated' -or
        $Result.trace.Count -ne $Inventory.candidates.Count -or $Result.delivery.Count -ne 3 -or $Result.openCount -ne $Inventory.openCount) {
        throw 'Unexpected synthetic review index'
    }
    if ($Role -ne 'Game') {
        if ($Result.delivery[1].declaredStatus -cne 'NotRun' -or $Result.delivery[1].targetType -cne $Role) { throw 'Promoted or mixed target role' }
        $Other = $Options.Clone(); $Other.TargetType = 'Game'
        Assert-Rejected 'pipeline.target' { & $Entry @Other }
        return
    }
    if ($WithProbe) {
        Assert-Rejected 'UHT identity' { Invoke-Sample {
            $Published.identity.targetType = 'Editor'
            $null = Write-Record 'review/Game-Shipping/Reflection/RurealSchema.json' $Published
        } }
        $Published.identity.targetType = 'Game'
        $null = Write-Record 'review/Game-Shipping/Reflection/RurealSchema.json' $Published
        Assert-Rejected 'runId' { Invoke-Sample { $P.rows[3].provenance.contentProbe.runId = $P.rows[1].provenance.contentProbe.runId } }
        return
    }
    Assert-Rejected 'pipeline.targetType' { Invoke-Sample { $P.targetType = 'Client' } }
    Assert-Rejected 'pipeline.module' { Invoke-Sample { $P.module = 'other' } }
    Assert-Rejected 'native startup host' { Invoke-Sample { $P.host.architecture = 'arm64' } }
    Assert-Rejected 'reviewDirectory' { Invoke-Sample { $B.reviewDirectory = $Project } }
    Assert-Rejected 'capture.directory' { Invoke-Sample { $P.buildMatrix[0].provenance.deployment.capture.directory = $B.targets[2].deployment.capture.directory } }
    Assert-Rejected 'features' { Invoke-Sample { $P.buildMatrix[2].provenance.deployment.manifestIdentity.features = @('other') } }
    Assert-Rejected 'targetTriple' { Invoke-Sample { $B.matrix[2].targetTriple = 'aarch64-pc-windows-msvc' } }
    Assert-Rejected 'deployment' { Invoke-Sample { $P.buildMatrix[1].provenance.deployment = $B.targets[2].deployment } }
    Assert-Rejected 'processId' { Invoke-Sample { $P.rows[1].provenance.processId = 0 } }
    Assert-Rejected 'Cook archive' { Invoke-Sample { $P.rows[0].provenance.archiveDirectory = $P.rows[2].provenance.archiveDirectory } }
    Assert-Rejected 'cargoSource' { Invoke-Sample { $B.targets[2].deployment.capture.cargoSource = $B.targets[0].deployment.capture.cargoSource } }
    Assert-Rejected 'cargoSha256' { Invoke-Sample { $P.buildMatrix[2].provenance.deployment.capture.cargoSha256 = '0' * 64 } }
    Assert-Rejected 'publishedIdentity' { Invoke-Sample { $B.targets[3].deployment.capture.publishedIdentity = $true } }
    Assert-Rejected 'shardCount' { Invoke-Sample { $B.targets[3].deployment.capture.shardCount = 2 } }
    Assert-Rejected 'targetTriple' { Invoke-Sample { $P.rows[0].targetTriple = 'aarch64-pc-windows-msvc' } }
    Assert-Rejected 'receiptSha256' { Invoke-Sample { $P.rows[0].provenance.buildRow.receiptSha256 = $B.targets[3].deployment.receiptSha256 } }
    Assert-Rejected 'loaded library' { Invoke-Sample { $P.rows[1].provenance.loadedLibraryPath = $P.rows[3].provenance.loadedLibraryPath } }
    Assert-Rejected 'executableSha256' { Invoke-Sample { $P.rows[1].provenance.executableSha256 = $P.rows[3].provenance.executableSha256 } }
    Assert-Rejected 'Unrequested' { Invoke-Sample { $P.rows[1].provenance.contentProbe.phase = 'rename' } }
    Assert-Rejected 'Repeated review' { Invoke-Sample { $R.trace.reviewId = $R.behavior.reviewId } }
    Assert-Rejected 'Repeated review command' { Invoke-Sample { $R.delivery.command = $R.behavior.command } }
    Assert-Rejected 'trace .*status' { Invoke-Sample { $R.trace.rows[0].status = 'Skipped' } }
    Assert-Rejected 'repeated trace member' { Invoke-Sample { $R.trace.rows[1].member = $R.trace.rows[0].member } }
    Assert-Rejected 'Duplicate candidate' { Invoke-Sample { $R.trace.rows[1] = $R.trace.rows[0] } }
    Assert-Rejected 'Repeated generated' { Invoke-Sample { $R.trace.rows[1].generated = $R.trace.rows[0].generated } }
    Assert-Rejected 'Repeated declaration' { Invoke-Sample {
        $R.trace.rows[1].origin = $R.trace.rows[0].origin
        $R.trace.rows[1].declaration = $R.trace.rows[0].declaration
    } }
    Assert-Rejected 'Invalid review anchor' { Invoke-Sample { $R.trace.rows[0].origin = 'Macro' } }
    Assert-Rejected 'Invalid evidence path' { Invoke-Sample { $R.trace.rows[0].generated = '../other.rs#example' } }
    Assert-Rejected 'Missing anchor' { Invoke-Sample { $R.trace.rows[0].marshal = 'Source/Rureal/Private/Types/RsFunction.cpp#MissingSample' } }
    Assert-Rejected 'target' { Invoke-Sample { $R.behavior.target = 'RurealTemplate' } }
    Assert-Rejected 'sourceRevision' { Invoke-Sample { $R.trace.sourceRevision = 'old' } }
    Assert-Rejected 'engineBuild' { Invoke-Sample { $R.delivery.engineBuild = 'other' } }
    Assert-Rejected 'editorManifestSha256' { Invoke-Sample { $R.behavior.editorManifestSha256 = '0' * 64 } }
    Assert-Rejected 'exitCode' { Invoke-Sample { $R.behavior.exitCode = 1 } }
    Assert-Rejected 'Separate UE' { Invoke-Sample { $R.delivery.logSha256 = $R.behavior.logSha256 } }
    Assert-Rejected 'verified' { Invoke-Sample { $P.cleanBuild.verified = 'true' } }
    Assert-Rejected 'entryCount' { Invoke-Sample { $P.cleanBuild.roots[0].entryCount = 1 } }
    Assert-Rejected 'sourceRevision' { Invoke-Sample { $P.sourceRevision = 'old' } }
    Assert-Rejected 'Wrong UE' { Invoke-Sample { $P.engineVersion.Changelist = 456 } }
    Assert-Rejected 'Missing pipeline configuration' { Invoke-Sample { $P.configurations = @('Shipping', 'Shipping') } }
    Assert-Rejected 'status' { Invoke-Sample { $P.buildMatrix[0].status = 'NotRun' } }
    Assert-Rejected 'Duplicate targetType' { Invoke-Sample { $P.buildMatrix[1] = $P.buildMatrix[0] } }
    Assert-Rejected 'rows by step' { Invoke-Sample { $P.rows = $P.rows[0..2] } }
    Assert-Rejected 'Duplicate step' { Invoke-Sample { $P.rows[1] = $P.rows[0] } }
    Assert-Rejected 'status' { Invoke-Sample { $P.rows[1].status = 'Blocked' } }
    Assert-Rejected 'arch' { Invoke-Sample { $P.rows[0].provenance.manifestIdentity.arch = 'arm64' } }
    Assert-Rejected 'reportSha256|Digest mismatch' { Invoke-Sample { $P.rows[0].provenance.reportSha256 = '0' * 64 } }
    Assert-Rejected 'packageReportVerified' { Invoke-Sample { $P.rows[1].provenance.packageReportVerified = $false } }
    Assert-Rejected 'rows by kind' { Invoke-Sample { $R.delivery.checks = @() } }
    Assert-Rejected 'worktree entry' { Invoke-Sample {
        ($R.delivery.checks | Where-Object { $_.kind -eq 'worktree' }).expectedPaths = @('Source/Other.cpp')
    } }
    Assert-Rejected 'tracked build' { Invoke-Sample {
        ($R.delivery.checks | Where-Object { $_.kind -eq 'worktree' }).expectedPaths = @('Intermediate/Rureal/Reflection/A.rureal.json')
    } }
    Assert-Rejected 'switches.status' { Invoke-Sample {
        ($R.delivery.checks | Where-Object { $_.kind -eq 'switches' }).status = 'Retained'
    } }
    $OriginalLegacy = [IO.File]::ReadAllText((Join-Path $Root 'review/legacy.diff'))
    Assert-Rejected 'Missing deleted line' { Invoke-Sample {
        $Check = $R.delivery.checks | Where-Object { $_.kind -eq 'legacy' }
        $Wrong = [IO.File]::ReadAllText((Join-Path $Root 'review/legacy.diff')).Replace('-legacy', '+legacy')
        $Check.evidence = 'legacy.diff#+legacy'; $Check.sha256 = Write-Sample 'review/legacy.diff' $Wrong
    } }
    $null = Write-Sample 'review/legacy.diff' $OriginalLegacy
    $OriginalClean = [IO.File]::ReadAllText((Join-Path $Root 'review/clean.log'))
    Assert-Rejected 'Missing or dirty input' { Invoke-Sample {
        $Check = $R.delivery.checks | Where-Object { $_.kind -eq 'clean' }
        $Wrong = $OriginalClean.Replace("Plugins/Rureal/Rust/target`t0", "Plugins/Rureal/Rust/target`t1")
        $Check.evidence = "clean.log#Plugins/Rureal/Rust/target`t1"; $Check.sha256 = Write-Sample 'review/clean.log' $Wrong
    } }
    $null = Write-Sample 'review/clean.log' $OriginalClean
    $OriginalWorktree = [IO.File]::ReadAllText((Join-Path $Root 'review/worktree.log'))
    $CleanWorktree = Invoke-Sample {
        $Check = $R.delivery.checks | Where-Object { $_.kind -eq 'worktree' }
        $Check.expectedPaths = @()
        $Check.evidence = 'worktree.log### fixture'
        $Check.sha256 = Write-Sample 'review/worktree.log' '## fixture'
    }
    if ($CleanWorktree.result -cne 'EvidenceLinked') { throw 'Rejected the documented clean-worktree case' }
    $null = Write-Sample 'review/worktree.log' $OriginalWorktree
    Assert-Rejected 'Non-success' { Invoke-Sample { $R.behavior.logSha256 = Write-Sample 'review/behavior.log' ($Behavior.Replace('{Success}', '{Skipped}')) } }
    Assert-Rejected 'Non-success' { Invoke-Sample { $R.behavior.logSha256 = Write-Sample 'review/behavior.log' (New-Log ($Inventory.requiredBehavior + $Inventory.requiredBehavior)) } }
    Assert-Rejected 'Missing automation' { Invoke-Sample { $R.behavior.logSha256 = Write-Sample 'review/behavior.log' (New-Log $Inventory.requiredBehavior[0..1]) } }
    Assert-Rejected 'Wrong or repeated Editor library' { Invoke-Sample {
        $R.behavior.logSha256 = Write-Sample 'review/behavior.log' ($Behavior.Replace($EditorImage, $B.targets[2].deployment.library))
    } }
    $null = Write-Sample 'review/behavior.log' $Behavior
    $OriginalVersions = [IO.File]::ReadAllText((Join-Path $Root 'review/versions.log'))
    Assert-Rejected 'M6-05' { Invoke-Sample {
        $Check = $R.delivery.checks | Where-Object { $_.kind -eq 'versions' }
        $Wrong = $OriginalVersions.Split("`n")[0] -replace 'host-abi=\d+', 'host-abi=0'
        $Check.evidence = "versions.log#$Wrong"; $Check.sha256 = Write-Sample 'review/versions.log' $Wrong
    } }
    Assert-Rejected 'M6-05' { Invoke-Sample {
        $Check = $R.delivery.checks | Where-Object { $_.kind -eq 'versions' }
        $Wrong = $OriginalVersions + "`n" + $OriginalVersions
        $Check.evidence = 'versions.log#' + $OriginalVersions.Split("`n")[0]
        $Check.sha256 = Write-Sample 'review/versions.log' $Wrong
    } }
    $null = Write-Sample 'review/versions.log' $OriginalVersions
    $OriginalShard = [IO.File]::ReadAllText((Join-Path $Root 'review/Game-Shipping/Reflection/one.rureal.json'))
    Assert-Rejected 'hash' { Invoke-Sample { $null = Write-Sample 'review/Game-Shipping/Reflection/one.rureal.json' '{ }' } }
    $null = Write-Sample 'review/Game-Shipping/Reflection/one.rureal.json' $OriginalShard
    Assert-Rejected 'library' { Invoke-Sample { $null = Write-Sample 'review/Game-Shipping/release/rureal_template.dll' 'different' } }
}

$null = New-Item -ItemType Directory -Path $Scratch
$PreviousReflection = $env:RUREAL_REFLECTION_DIR
try {
    $env:RUREAL_REFLECTION_DIR = $null
    Invoke-ReviewScenario 'Game' 'Win64' 'x86_64'
    Invoke-ReviewScenario 'Game' 'Win64' 'x86_64' -WithProbe
    Invoke-ReviewScenario 'Client' 'Linux' 'x86_64'
    Invoke-ReviewScenario 'Server' 'Win64' 'arm64'
    Write-Host 'Synthetic M6-06 reader cases only. No release evidence collected.'
} finally {
    $env:RUREAL_REFLECTION_DIR = $PreviousReflection
    [IO.Directory]::Delete($Scratch, $true)
}
