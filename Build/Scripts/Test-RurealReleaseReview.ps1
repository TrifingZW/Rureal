#Requires -Version 7.0
<#
.SYNOPSIS
    Link M6-06 review evidence offline, or list the alignment inventory only.
.DESCRIPTION
    Reads immutable inputs. Never invokes UE, Cargo, a collector, Git or a command
    from a report. Throws on incomplete or inconsistent evidence; emits a single
    index, not a certification, coverage measurement or performance result.
    See Docs/Interop-Alignment.zh-CN.md for the supplemental capture layout.
.PARAMETER EvidenceDirectory
    Original M5-05 pipeline directory with review/ supplements and release-review.json.
.PARAMETER SourceRevision
    Independent expected revision, also supplied to M5-05 as -SourceRevision.
.PARAMETER EngineBuild
    Expected UE major.minor.patch-changelist plus BranchName. BuildId comes from each UBT receipt.
.PARAMETER TargetType
    Expected packaged role, paired with the same slice's Development Editor.
    Platform, Architecture, ProjectName and Module are expectations, never
    inferred from a report. Defaults select the historical Win64 Game fixture.
#>
[CmdletBinding(DefaultParameterSetName = 'Evidence')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Inventory')] [switch] $InventoryOnly,
    [Parameter(Mandatory, ParameterSetName = 'Evidence')] [string] $EvidenceDirectory,
    [Parameter(Mandatory, ParameterSetName = 'Evidence')] [string] $SourceRevision,
    [Parameter(Mandatory, ParameterSetName = 'Evidence')] [string] $EngineBuild,
    [Parameter(ParameterSetName = 'Evidence')] [ValidateSet('Game', 'Client', 'Server')] [string] $TargetType = 'Game',
    [Parameter(ParameterSetName = 'Evidence')] [ValidateNotNullOrEmpty()] [string] $Platform,
    [Parameter(ParameterSetName = 'Evidence')] [ValidateNotNullOrEmpty()] [string] $Architecture,
    [Parameter(ParameterSetName = 'Evidence')] [string] $ProjectName = 'RurealTemplate',
    [Parameter(ParameterSetName = 'Evidence')] [string] $Module = 'rureal_template'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'RurealReleaseTargetMatrix.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseTargetDeployment.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseContract.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseReviewAlignment.ps1')
. (Join-Path $PSScriptRoot 'RurealReleaseReviewPipeline.ps1')

function Get-ReviewAnchor([string] $Base, $Reference, [string] $Extension) {
    if ($Reference -isnot [string]) { throw 'Expected a file#literal reference.' }
    $Name, $Literal = $Reference -split '#', 2
    Assert-ReviewText $Literal 'anchor'
    $Name = $Name.Replace('\', '/')
    if ($Name -cnotmatch $Extension -or $Literal -match '[\r\n]') {
        throw "Invalid review anchor: $Reference (file '$Name', extension '$Extension')"
    }
    $File = Get-ReviewFile $Base $Name
    if (![IO.File]::ReadAllText($File).Contains($Literal, [StringComparison]::Ordinal)) {
        throw "Missing anchor: $File#$Literal"
    }
    [ordered] @{ file = $File; anchor = $Literal; sha256 = Get-RurealReleaseDigest $File }
}

# A branch header distinguishes a clean porcelain capture from an empty log.
# Require the approved paths exactly, not just a self-declared clean status.
function Assert-ReviewWorktree([string[]] $Lines, $Paths) {
    if ($Lines[0] -cnotmatch '^## \S' -or $Paths -isnot [array] -or $Lines.Count -ne 1 + $Paths.Count) {
        throw 'Expected Git branch header and the approved worktree paths'
    }
    $Unseen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($File in $Paths) {
        Assert-ReviewText $File 'expected path'
        Assert-ReleaseTrackedPath $File
        if (!$Unseen.Add($File)) { throw "Duplicate expected path: $File" }
    }
    foreach ($Line in ($Lines | Select-Object -Skip 1)) {
        if ($Line -cnotmatch '^(?!  )(?:[ MAD][ MD]|\?\?) ([^"\\]+)$' -or !$Unseen.Remove($Matches[1])) {
            throw "Unexpected worktree entry: $Line"
        }
    }
}

function Get-SourceTraces($Round, $Candidates) {
    $Rows = Get-ReviewIndex $Round.rows 'candidate' $Candidates.Count
    $Seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $Origins = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($Name in $Candidates.Keys) {
        $Row = $Rows[$Name]
        Assert-ReviewFields $Row @{ candidate = $Name; status = 'Reviewed' } "trace $Name"
        if ($Row.Count -ne 7 -or $Row.origin -isnot [string] -or $Row.origin -cnotin 'UHT', 'Macro' -or
            $Row.member -isnot [string] -or $Row.member -cnotmatch '^/Script/\w+\.\S+ .+\S$' -or !$Seen.Add($Row.member)) {
            throw "Invalid or repeated trace member/output: $Name"
        }
        $null = $Origins.Add($Row.origin)
        $Suffix = if ($Row.origin -ceq 'Macro') { '\.rs$' } else { '\.h$' }
        $Output = Get-ReviewAnchor (Join-Path $Root 'review/generated') $Row.generated '\.rs$'
        if (!$Seen.Add('generated|' + $Output.file.ToUpperInvariant() + '#' + $Output.anchor)) { throw "Repeated generated anchor: $Name" }
        $Declaration = Get-ReviewAnchor (Join-Path $Root 'review/declarations') $Row.declaration $Suffix
        if (!$Seen.Add('declaration|' + $Declaration.file.ToUpperInvariant() + '#' + $Declaration.anchor)) {
            throw "Repeated declaration anchor: $Name"
        }
        [ordered] @{
            id = $Candidates[$Name]; candidate = $Name; origin = $Row.origin; member = $Row.member
            declaration = $Declaration
            generated = $Output
            marshal = Get-ReviewAnchor $Plugin $Row.marshal '^Source/.+\.(cpp|h)$'
        }
    }
    if ($Origins.Count -ne 2) { throw 'Trace both UHT and macro declarations.' }
}

function Get-AutomationLinks($Round, [string] $Log, $Cases, $Editor) {
    $File = Get-ReviewFile $Root $Log
    Assert-ReviewHash $File $Round.logSha256
    $Prefix = '^(?:\[[^\]]*\]\s*)*'
    $Event = $Prefix + 'LogAutomationController: (?:[A-Za-z]+: )?Test (Started|Completed)\.(?: Result=\{([^}]+)\})? Name=\{[^}]+\} Path=\{([^}]+)\}\s*$'
    $Queue = $Prefix + 'LogAutomationCommandLine: (?:[A-Za-z]+: )?\.\.\.Automation Test Queue Empty (\d+) tests performed\.\s*$'
    $Load = $Prefix + 'LogRureal: (?:Log: )?Rureal module loaded: ' + [regex]::Escape($Editor.identity.module) + ' \((.+)\)\.$'
    $Image = "/$($Editor.runtimeRelative)/$($Editor.library)"
    $Comparison = if ($Editor.identity.platform -ceq 'Win64') { [StringComparison]::OrdinalIgnoreCase } else { [StringComparison]::Ordinal }
    $Started = [Collections.Generic.Dictionary[string,int]]::new([StringComparer]::Ordinal)
    $Completed = [Collections.Generic.Dictionary[string,int]]::new([StringComparer]::Ordinal)
    $Closed = $false; $Loaded = $false
    $LineNumber = 0
    foreach ($Line in [IO.File]::ReadAllLines($File)) {
        $LineNumber++
        if ($Line -cmatch $Load) {
            $LoadedPath = $Matches[1].Replace('\', '/')
            if ($Loaded -or !('/' + $LoadedPath).EndsWith($Image, $Comparison)) {
                throw "Wrong or repeated Editor library in $Log"
            }
            if ([IO.Path]::IsPathFullyQualified($LoadedPath)) { Assert-ReviewPath $LoadedPath $Editor.libraryPath 'Editor library' }
            $Loaded = $true
        } elseif ($Line -cmatch $Event) {
            $Action, $Result, $Path = $Matches[1], $Matches[2], $Matches[3]
            if ($Closed -or !$Loaded) { throw "Out-of-run automation event: $Path" }
            if ($Action -ceq 'Started' -and !$Result -and !$Started.ContainsKey($Path)) { $Started.Add($Path, $LineNumber) }
            elseif ($Action -ceq 'Completed' -and $Result -ceq 'Success' -and $Started.ContainsKey($Path) -and !$Completed.ContainsKey($Path)) {
                $Completed.Add($Path, $LineNumber)
            } else { throw "Non-success or unordered automation event: $Line" }
        } elseif ($Line -cmatch $Queue) {
            if ($Closed -or [int] $Matches[1] -ne $Completed.Count -or $Started.Count -ne $Completed.Count) {
                throw "Inconsistent automation queue in $Log"
            }
            $Closed = $true
        } elseif ($Line -cmatch ($Prefix + 'LogAutomation(?:Controller|CommandLine): .*?(?:Test (?:Started|Completed|Skipped)\.|Automation Test Queue Empty)')) {
            throw "Malformed automation event: $Line"
        }
    }
    if (!$Closed) { throw "Missing automation queue summary: $Log" }
    if ($Completed.Count -ne $Cases.Count) { throw "Missing automation cases or unexpected tests: $Log" }
    foreach ($Path in $Cases.Keys) {
        if ($Completed.Keys -cnotcontains $Path) { throw "Missing automation case $Path in $Log" }
        $Id, $Source, $Control, $Diagnostic, $Effect = $Cases[$Path]
        $Test = Get-ReviewFile $Plugin "Source/$Source"
        $Text = [IO.File]::ReadAllText($Test)
        foreach ($Anchor in $Path, $Control, $Diagnostic, $Effect) {
            if (!$Text.Contains($Anchor)) { throw "Review assertion changed: $Test#$Anchor" }
        }
        [ordered] @{
            id = $Id; test = $Path; log = $Log; start = $Started[$Path]; success = $Completed[$Path]
            file = $Test; sha256 = Get-RurealReleaseDigest $Test; control = $Control; diagnostic = $Diagnostic; effect = $Effect
        }
    }
}

$Plugin = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$Alignment = Get-ReviewAlignment `
    ([IO.File]::ReadAllLines((Join-Path $Plugin 'Docs/Interop-Alignment.zh-CN.md'))) `
    ([IO.File]::ReadAllLines((Join-Path $Plugin 'Docs/UnrealSharp-Component-Analysis.zh-CN.md'))) `
    ([IO.File]::ReadAllText((Join-Path $Plugin 'Docs/Rureal-Interop-Codegen-Roadmap.zh-CN.md')))

# Success means the test observed the expected failure AND checked post-state.
# UE can consume expected diagnostics; do not infer rollback from a log substring.
$Behavior = [ordered] @{
    'Rureal.Interop.K2StructWritebackFailure' = @('M4-02', 'RurealEditor/Private/Diagnostics/RsK2StructWritebackFailureAutomationTests.cpp',
        'K2 executes the result node', 'EResult::InvalidArgument', 'bReject ? OldNumber : 17')
    'Rureal.Interop.GeneratedProcessEventContainerOutputStaging' = @('M4-02', 'Rureal/Private/Runtime/RsGeneratedProcessEventContainerOutputStagingTest.cpp',
        'Receiver->ProcessEvent(Probe, Params)', 'EResult::InvalidArgument', 'bRejectReturn ? CallerMap : WrittenMap')
    'Rureal.Runtime.FailedEntryReflection' = @('M1-05', 'Rureal/Private/Runtime/RsFailedEntryReflectionTest.cpp',
        'Earlier entry committed', 'Entry failure propagated', 'Failed entry removes its module extension')
}
$Abi = [ordered] @{
    'Rureal.Interop.ForwardFrameTypedLookup' = @('M2-01', 'Rureal/Private/Binds/Bind_UReflection.cpp',
        'Published key resolves', 'Parameter size mismatch', 'Incorrect parameter byte count is rejected')
    'Rureal.DescriptorHeaderRejections' = @('M2-01', 'Rureal/Private/Runtime/RsDescriptorValidationTests.cpp',
        'TestScriptTypeDescriptorHeader', 'descriptor ABI/size mismatch', 'rejects a full-size descriptor with the wrong ABI version')
}
$Index = [ordered] @{
    id = 'M6-06'; result = 'InventoryOnly'; releaseDecision = 'NotEvaluated'; performance = 'NotEvaluated'
    alignment = $Alignment.differences; openCount = $Alignment.openCount; candidates = $Alignment.candidates
    alignmentStatus = if ($Alignment.openCount) { 'Open' } else { 'Classified' }
    requiredBehavior = @($Behavior.Keys); requiredAbi = @($Abi.Keys)
}
if ($InventoryOnly) { return [pscustomobject] $Index }

if (!$PSBoundParameters.ContainsKey('Platform')) { $Platform = $script:RurealCertifiedPlatform }
if (!$PSBoundParameters.ContainsKey('Architecture')) { $Architecture = $script:RurealCertifiedArchitecture }
$Selection = Get-RurealReleaseTarget $ProjectName $Platform $Architecture $TargetType 'Development' $Module
$Root = [IO.Path]::TrimEndingDirectorySeparator((Get-Item -LiteralPath $EvidenceDirectory -Force).FullName)
$Review = Read-ReviewJson (Get-ReviewFile $Root 'release-review.json')
$Reviews = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$Commands = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
foreach ($Name in 'trace', 'behavior', 'delivery') {
    $Round = $Review[$Name]
    Assert-ReviewFields $Round @{ status = 'Reviewed'; exitCode = 0L; sourceRevision = $SourceRevision; engineBuild = $EngineBuild } $Name
    foreach ($Key in 'reviewId', 'command') { Assert-ReviewText $Round[$Key] "$Name.$Key" }
    if (!$Reviews.Add($Round.reviewId)) { throw "Repeated review ID: $($Round.reviewId)" }
    # Three independent rounds must not share one recorded command.
    if (!$Commands.Add($Round.command)) { throw "Repeated review command: $Name" }
}
if ($Review.behavior.logSha256 -ceq $Review.delivery.logSha256) { throw 'Separate UE behavior and ABI runs required.' }
$Index.sourceRevision = $SourceRevision
$Index.engineBuild = $EngineBuild
$Index.pipeline = Get-ReviewFile $Root 'release-pipeline-evidence.json'
$Index.inputs = $Review
foreach ($Id in 'M6-06', 'M6-05', 'M5-05', 'M5-03', 'M5-01', 'M2-01', 'M1-05', 'M4-02') {
    if (!$Alignment.roadmapIds.Contains($Id)) { throw "Unknown review ID: $Id" }
}
$Index.trace = @(Get-SourceTraces $Review.trace $Alignment.candidates)
$Index.delivery = @(Get-DeliveryLinks $Review.pipelineSha256 $Selection)
$Editor = $Index.delivery | Where-Object { $_.targetType -ceq 'Editor' -and $_.configuration -ceq 'Development' }
foreach ($Round in $Review.trace, $Review.behavior, $Review.delivery) {
    Assert-ReviewFields $Round @{ target = $Editor.target; configuration = $Editor.configuration; editorManifestSha256 = $Editor.manifestSha256 } $Round.reviewId
    foreach ($Field in 'platform', 'arch', 'targetTriple', 'module', 'targetType', 'ueBuildId') {
        if ($Round.Contains($Field)) { Assert-ReviewFields $Round @{ $Field = $Editor.identity[$Field] } $Round.reviewId }
    }
    if ($Round.Contains('architecture')) { Assert-ReviewFields $Round @{ architecture = $Editor.identity.arch } $Round.reviewId }
}
$Index.behavior = @(Get-AutomationLinks $Review.behavior 'review/behavior.log' $Behavior $Editor)
$Index.abi = @(Get-AutomationLinks $Review.delivery 'review/abi.log' $Abi $Editor)
$Index.errorPaths = @(
    Get-ReviewAnchor $Plugin "Source/Rureal/Private/Types/RsFunction.cpp#Rust script function '%s' failed with code %d." '\.cpp$'
    Get-ReviewAnchor $Plugin 'Source/Rureal/Private/Runtime/RsRuntimeHost.cpp#RollbackEntryReflection(Reflection)' '\.cpp$'
)
$Checks = @{ worktree = 'ExpectedOnly'; legacy = 'Removed'; switches = 'Removed'; clean = 'Empty'; versions = 'Reviewed' }
$Receipts = Get-ReviewIndex $Review.delivery.checks 'kind' $Checks.Count
$Seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($Kind in $Checks.Keys) {
    $Receipt = $Receipts[$Kind]
    Assert-ReviewFields $Receipt @{ kind = $Kind; status = $Checks[$Kind] } $Kind
    Assert-ReviewText $Receipt.command "$Kind.command"
    Assert-ReviewFields $Receipt @{ exitCode = 0L } $Kind
    $Link = Get-ReviewAnchor (Join-Path $Root 'review') $Receipt.evidence '\.(log|txt|diff|json|tsv)$'
    $Lines = [IO.File]::ReadAllLines($Link.file)
    if ($Lines -cnotcontains $Link.anchor) { throw "Expected a complete $Kind receipt line" }
    switch ($Kind) {
        worktree { Assert-ReviewWorktree $Lines $Receipt.expectedPaths }
        clean {
            # Other build roots are covered by M5-05, including staged Cargo in Intermediate.
            $Extras = 'Saved/Cooked', 'Saved/StagedBuilds', 'Rust/target', 'Plugins/Rureal/Rust/target'
            if ($Lines.Count -ne $Extras.Count) { throw 'Missing clean input observations' }
            foreach ($Dir in $Extras) {
                if ($Lines -cnotcontains "$Dir`t0") { throw "Missing or dirty input: $Dir" }
            }
        }
        versions {
            # Compare only the summary produced by M6-05. Its shared reader owns
            # declaration checks; never invoke the Git precheck from this reader.
            $Versions = Get-ReleaseVersions { param($File) [IO.File]::ReadAllText((Join-Path $Plugin $File)) }
            $Summary = foreach ($Field in $Versions.Keys) { "$Field=$($Versions[$Field])" }
            $Expected = [regex]::Escape('Release declarations: ' + ($Summary -join ', '))
            if (@($Lines -cmatch '^Release declarations:').Count -ne 1 -or
                $Link.anchor -cnotmatch ('^' + $Expected + '; [1-9]\d* bindings; [1-9]\d* tracked paths\.$')) {
                throw 'Expected one matching M6-05 release contract summary'
            }
        }
        default {
            if (!$Link.file.EndsWith('.diff') -or $Link.anchor -cnotmatch '^-(?!-).*\S' -or
                !($Lines -cmatch '^--- a/') -or !($Lines -cmatch '^@@ -')) { throw "Missing deleted line for $Kind" }
        }
    }
    if (!$Seen.Add($Link.file + '#' + $Link.anchor) -or !$Link.sha256.Equals($Receipt.sha256)) { throw "Invalid $Kind receipt" }
}
$Index.versionCheck = [ordered] @{ id = 'M6-05'; receipt = $Receipts.versions; declarations = $Versions }
$Index.contracts = @(
    Get-ReviewAnchor $Plugin 'Rust/crates/rureal-sys/host_abi.inl#RUREAL_HOST_VERSION(' '\.inl$'
    Get-ReviewAnchor $Plugin 'Rust/crates/rureal-sys/script_descriptors.inl#RUREAL_SCRIPT_DESCRIPTOR(' '\.inl$'
)
$Index.result = 'EvidenceLinked'
[pscustomobject] $Index
