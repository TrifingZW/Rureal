#Requires -Version 7.0
<#
.SYNOPSIS
    M6-05 positive and negative examples for the release precheck.
.DESCRIPTION
    Mutations are confined to strings in this process. No Pester dependency,
    Git operations, temporary repositories, generated files or build tools.
    A negative example must fail for its intended reason, not just throw.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'RurealReleaseContract.ps1')

function Assert-Refused([string] $Reason, [scriptblock] $Example) {
    try { $null = & $Example }
    catch {
        if (!$_.Exception.Message.Contains($Reason, [StringComparison]::Ordinal)) { throw }
        return
    }
    throw "Expected release rejection containing '$Reason'."
}

# Seed version examples from the actual source, not a parallel set of constants.
$FixtureRoot = Join-Path $PSScriptRoot '../..'
$Samples = @{}
$ReadSample = {
    param([string] $Relative)
    if (!$Samples.ContainsKey($Relative)) {
        $Samples[$Relative] = [IO.File]::ReadAllText((Join-Path $FixtureRoot $Relative))
    }
    return $Samples[$Relative]
}
$Baseline = Get-ReleaseVersions $ReadSample
function Assert-SourceDrift([string] $Path, [string] $Pattern, [string] $Replacement, [string] $Reason) {
    $Original = $Samples[$Path]
    try {
        $Samples[$Path] = $Original -creplace $Pattern, $Replacement
        if ($Original -ceq $Samples[$Path]) { throw "Fixture did not change $Path." }
        Assert-Refused $Reason { Get-ReleaseVersions $ReadSample }
    } finally {
        $Samples[$Path] = $Original
    }
}
Assert-SourceDrift 'Rust/crates/rureal-sys/host_abi.inl' 'RUREAL_HOST_VERSION\(' "RUREAL_HOST_VERSION(7, 8, 5)`nRUREAL_HOST_VERSION(" 'expected one declaration'
Assert-SourceDrift 'Source/Rureal/Public/Interop/RsHostAbi.h' 'AbiVersion = Version;' 'AbiVersion = 77;' 'RsHostAbi.h: AbiVersion'
Assert-SourceDrift 'Rust/crates/rureal-sys/build_host_abi.rs' 'ABI_VERSION: i32 = \{version\};' 'ABI_VERSION: i32 = 77;' 'build_host_abi.rs: ABI_VERSION'
Assert-SourceDrift 'Rust/crates/rureal-sys/src/script.rs' 'SCRIPT_ABI_VERSION: i32 = [0-9]+' 'SCRIPT_ABI_VERSION: i32 = 77' 'class-abi'
Assert-SourceDrift 'Source/Rureal/Public/Interop/RsInterop.h' 'ScriptTypeAbiVersion = [0-9]+' 'ScriptTypeAbiVersion = 77' 'type-abi'
Assert-SourceDrift 'Rust/crates/rureal-macros/src/macros/uclass.rs' '::rureal::sys::SCRIPT_ABI_VERSION' '::rureal::sys::SCRIPT_TYPE_ABI_VERSION' 'uclass.rs: class-abi'
Assert-SourceDrift 'Rust/crates/rureal-codegen/src/model.rs' 'SCHEMA_VERSION: u64 = [0-9]+' 'SCHEMA_VERSION: u64 = 77' 'reflection-schema'
Assert-SourceDrift 'Source/RurealGlue/Exporter/ReflectionSpecs.cs' 'IrVersion = [0-9]+' 'IrVersion = 77' 'reflection-ir'
Assert-SourceDrift 'Source/RurealGlue/Exporter/ReflectionExporter.cs' 'ReflectionSpecs\.IrVersion' 'ReflectionSpecs.SchemaVersion' 'ReflectionExporter.cs: irVersion'
Assert-SourceDrift 'Rust/xtask/src/identity.rs' 'rureal_codegen::check_snapshot_version' 'legacy_reader' 'shared check_snapshot_version'

$Rows = @(foreach ($Key in $Baseline.Keys) { '| `{0}` | `{1}` | example |' -f $Key, $Baseline[$Key] })
$Table = $Rows -join "`r`n"
Assert-ReleaseDocument 'example.md' $Table $Baseline
Assert-Refused 'expected one declaration' { Assert-ReleaseDocument 'example.md' ($Table + "`n" + $Rows[0]) $Baseline }
Assert-Refused 'expected one declaration' { Assert-ReleaseDocument 'example.md' ($Table.Replace($Rows[1], '')) $Baseline }
Assert-Refused 'example.md: reflection-ir' {
    Assert-ReleaseDocument 'example.md' ($Table.Replace($Rows[-1], '| `reflection-ir` | `77` | ahead |')) $Baseline
}
Assert-Refused 'malformed version cell' {
    Assert-ReleaseDocument 'example.md' ($Table.Replace($Rows[0], '| `host-abi` | `latest` | unknown |')) $Baseline
}

# Any other tracked Markdown may repeat a version-key row only as a mirror.
Assert-ReleaseDocumentMirror 'docs/mirror.md' $Rows[0] $Baseline
Assert-Refused 'duplicate version declaration' {
    Assert-ReleaseDocumentMirror 'docs/mirror.md' ($Rows[0] + "`n" + $Rows[0]) $Baseline
}
Assert-Refused 'docs/mirror.md: reflection-ir' {
    Assert-ReleaseDocumentMirror 'docs/mirror.md' ($Rows[-1].Replace('`1`', '`77`')) $Baseline
}
Assert-Refused 'malformed version cell' {
    Assert-ReleaseDocumentMirror 'docs/mirror.md' ($Rows[0].Replace('`6`', '`six`')) $Baseline
}

# A prose summary is a declaration too: it must mirror the same values once.
$Summary = '发布版本线：' + (($Baseline.Keys | ForEach-Object { '`{0}` {1}' -f $_, $Baseline[$_] }) -join ' / ')
Assert-ReleaseDocumentMirror 'docs/summary.md' $Summary $Baseline
Assert-Refused 'docs/summary.md: host-abi' {
    $DeclaredHost = '`host-abi` ' + $Baseline['host-abi']
    Assert-ReleaseDocumentMirror 'docs/summary.md' ($Summary.Replace($DeclaredHost, '`host-abi` ' + ([int] $Baseline['host-abi'] + 1))) $Baseline
}
Assert-Refused 'duplicate version declaration' {
    Assert-ReleaseDocumentMirror 'docs/summary.md' ($Summary + "`n" + $Summary) $Baseline
}
Assert-Refused 'duplicate version declaration' {
    Assert-ReleaseDocumentMirror 'docs/summary.md' ($Rows[0] + "`n" + '`host-abi` ' + $Baseline['host-abi']) $Baseline
}

$OptionsSource = & $ReadSample 'Rust/xtask/src/options.rs'
$Template = & $ReadSample 'Templates/RustOnly/README.md'
Assert-ReleaseStageExample 'template.md' $Template $OptionsSource
Assert-Refused 'missing --architecture' {
    Assert-ReleaseStageExample 'template.md' ($Template.Replace('--architecture', '')) $OptionsSource
}
Assert-Refused 'unknown stage option' {
    Assert-ReleaseStageExample 'template.md' ($Template.Replace('--platform', '--bad-platform')) $OptionsSource
}

$Sheets = [ordered] @{
    'keyed_bindings_a.inl' = 'RUREAL_KEYED_BINDING(Bind_A, Read, "Bind_A_Read_v1_i32_u64_c64", I32, U64)'
    'keyed_bindings_b.inl' = 'RUREAL_REQUIRED_REGISTRATION(Bind_RsScript, Store, "Bind_RsScript_Store_v2_bool_ptr_c64", store, Bool, Ptr)'
    'reflection_bindings_a.inl' = 'RUREAL_PUBLISHED_BINDING(Bind_B, Read, "Bind_B_Read_v1", 0, I32)'
    'forward_frame_abi.inl' = @'
RUREAL_FORWARD_FRAME_BINDER(Bind_A, c64)
RUREAL_FORWARD_FRAME_SLOT_KIND(I32, 1)
RUREAL_FORWARD_FRAME_FAILURE(Invalid, -1)
RUREAL_FORWARD_FRAME(OPEN, Open, OpenV1, OpenV1_ptr_u64_c64, ptr, u64)
'@
}
if ((Assert-ReleaseBindings $Sheets) -ne 4) { throw 'Expected four distinct binding rows.' }
function Assert-RejectedRow([string] $Row, [string] $Reason) {
    $Sheets['keyed_bindings_extra.inl'] = $Row
    try { Assert-Refused $Reason { Assert-ReleaseBindings $Sheets } }
    finally { $Sheets.Remove('keyed_bindings_extra.inl') }
}
Assert-RejectedRow 'RUREAL_KEYED_BINDING(Bind_a, read, "Bind_a_read_v2_i32_c64", I32)' 'duplicate binding'
Assert-RejectedRow 'RUREAL_KEYED_BINDING(Bind_B, Read, "Bind_B_Read_v2_i32_c64", I32)' 'duplicate binding'
Assert-RejectedRow 'RUREAL_KEYED_BINDING(Bind_A, OpenV1, "Bind_A_OpenV1_v1_ptr_c64", Ptr)' 'duplicate binding'
Assert-RejectedRow 'RUREAL_KEYED_BINDING(Bind_A, Open, "Bind_A_Open_v1_ptr_c64", Ptr)' 'duplicate binding'
Assert-RejectedRow 'RUREAL_KEYED_BINDING(Bind_A, Other, "Bind_A_Read_v1_i32_u64_c64", I32, U64)' 'duplicate key'
Assert-RejectedRow 'RUREAL_KEYED_BINDING(Bind_A, Raw, "Raw", Void)' 'unversioned key'
Assert-RejectedRow 'RUREAL_KEYED_BINDING(Bind_A, Raw, "Bind_A_Raw_v0_void_c64", Void)' 'unversioned key'
Assert-RejectedRow 'RUREAL_KEYED_BINDING(Bind_A, Raw, "Bind_A_Raw_v1_void_c64", I32)' 'expected'
Assert-RejectedRow 'RUREAL_REQUIRED_REGISTRATION(Bind_RsScript, Other, "Bind_RsScript_Other_v1_bool_c64", store, Bool)' 'duplicate registration field'
Assert-RejectedRow 'RUREAL_UNKNOWN(Bind_A, Missing)' 'malformed or unknown'
Assert-RejectedRow '// empty sheet' 'empty binding schema'

# The shared direct readers and the native-only pointer bridge deliberately
# have the same logical names. Mutate the real sources, never the checkout.
$ActorSheet = 'keyed_bindings_ururealfastpath.inl'
$SharedReaders = & $ReadSample "Rust/crates/rureal-core/$ActorSheet"
$ActorFile = 'Source/Rureal/Private/Binds/Bind_URurealFastPath.cpp'
$ActorSource = & $ReadSample $ActorFile
$null = Assert-ReleaseBindings @{ $ActorSheet = $SharedReaders }
Assert-ReleaseRegistrations $ActorFile $ActorSource
$DirectRow = Get-ReleaseDeclaration $ActorSheet $SharedReaders '^(RUREAL_KEYED_BINDING\(Bind_URurealFastPath,\s*GetActorLocation,[^\r\n]+\))'
$LegacyRow = Get-ReleaseDeclaration $ActorFile $ActorSource '^[ \t]*(RUREAL_KEYED_BINDING\(Bind_URurealFastPath::Abi6,\s*GetActorLocation,[^\r\n]+\))'
Assert-Refused 'missing shared v2 key' {
    Assert-ReleaseBindings @{ $ActorSheet = $SharedReaders.Replace($DirectRow, '') }
}
function Assert-RejectedActorEdit([string] $From, [string] $To, [string] $Reason) {
    $Changed = $ActorSource.Replace($From, $To)
    if ($Changed -ceq $ActorSource) { throw "Fixture did not change $ActorFile at '$From'." }
    Assert-Refused $Reason { Assert-ReleaseRegistrations $ActorFile $Changed }
}
Assert-RejectedActorEdit $LegacyRow "// $LegacyRow" 'expected exactly four ABI 6 registrations'
Assert-RejectedActorEdit $LegacyRow "$LegacyRow`n$LegacyRow" 'duplicate binding'
Assert-RejectedActorEdit 'GetActorRotation_v1_bool_ptr_' 'GetActorLocation_v1_bool_ptr_' 'duplicate key'
Assert-RejectedActorEdit $LegacyRow ($LegacyRow + "`n" + $LegacyRow.Replace('GetActorLocation', 'GetExtra')) 'expected exactly four ABI 6 registrations'
# Even a self-consistent key and token change from Ptr to U64 breaks the published signature.
$WrongType = $LegacyRow.Replace('_bool_ptr_', '_bool_u64_').Replace('Bool, Ptr,', 'Bool, U64,')
Assert-RejectedActorEdit $LegacyRow $WrongType 'missing exact ABI 6 registration'
Assert-RejectedActorEdit 'bool GetActorLocation(void* Address,' 'bool GetActorLocation(uint64 Address,' 'ABI 6 GetActorLocation wrapper'
Assert-RejectedActorEdit 'ReadAddress(Location, Address,' 'ReadAddress(Scale, Address,' 'ABI 6 GetActorLocation wrapper'
Assert-RejectedActorEdit 'RUREAL_ACTOR_READER(ActorLocation, Location)' 'RUREAL_ACTOR_READER(ActorLocation, Scale)' 'GetActorLocation reader'
Assert-RejectedActorEdit 'namespace Abi6' 'namespace Abi60' 'misplaced ABI 6 registration block'
Assert-Refused 'unreviewed registration' { Assert-ReleaseRegistrations 'Example.cpp' $LegacyRow }
Assert-RejectedActorEdit $LegacyRow "BIND_RUREAL_FUNCTION(GetActorLocation)`n$LegacyRow" 'unreviewed registration'
Assert-RejectedActorEdit $LegacyRow "FRsBindsRegistry::RegisterBoundFunction(Args);`n$LegacyRow" 'unreviewed registration'

$TestFile = 'Source/RurealEditor/Private/Diagnostics/RsAutomationTests.cpp'
$ExistingFixture = & $ReadSample $TestFile
Assert-ReleaseRegistrations $TestFile $ExistingFixture
Assert-ReleaseRegistrations 'Example.cpp' @'
// BIND_RUREAL_FUNCTION(Comment)
/* FRsBindsRegistry::RegisterBoundFunction(Ignored); */
const char* Message = "BIND_RUREAL_FUNCTION(NotCode)";
'@
Assert-Refused 'unreviewed registration' { Assert-ReleaseRegistrations $TestFile ($ExistingFixture + "`nBIND_RUREAL_FUNCTION(Other)") }
Assert-Refused 'unreviewed registration' { Assert-ReleaseRegistrations 'Example.h' "FRsBindsRegistry::RegisterBoundFunction /*bare*/`n(Args);" }
Assert-Refused 'unreviewed registration' { Assert-ReleaseRegistrations 'Example.inl' 'FRsBindsRegistry::RegisterTypedBoundFunction(Args);' }
Assert-Refused 'unreviewed registration' { Assert-ReleaseRegistrations 'Example.cpp' 'RUREAL_KEYED_BINDING(Bind_A, Raw, "Raw", Void)' }

foreach ($Path in @('Build/Scripts/Rureal.Automation.csproj', 'Build/Fixtures/Benchmark/lib.rs', 'Rust/Cargo.lock',
        'Rust/crates/rureal-codegen/tests/generated_compile.rs', 'Rust/crates/demo/src/bin/example.rs', 'tests/fixtures/schema.json')) {
    Assert-ReleaseTrackedPath $Path
}
foreach ($Path in @('Intermediate/Rureal/Reflection/A.rureal.json', 'Docs/Old.rureal.json', 'Rust\target\debug\out.rs',
        'Build/Scripts/obj/project.assets.json', 'Source/RurealGlue/bin/Release/file.xml', 'Binaries/Rust/Win64/old.txt',
        'Other/Foo.Development.Game.RurealLoad.json', 'Other/RurealLoadOrder.json', 'Other/A.dll', 'Other/GameplayTags.tsv',
        'Other/TargetMetadata.json', 'Other/MyGame.target', 'Rust/crates/rureal-engine/src/generated.rs')) {
    Assert-Refused 'tracked build' { Assert-ReleaseTrackedPath $Path }
}
foreach ($Path in @('Other/release-pipeline-evidence.json', 'Other/release-review.json', 'Build/Scripts/review/abi.log',
        'Build/Scripts/review/legacy.diff')) {
    Assert-Refused 'tracked release evidence' { Assert-ReleaseTrackedPath $Path }
}
if ('// @generated by rureal-codegen. Do not edit.' -cnotmatch $script:ReleaseGeneratedHeader -or
    '// Generated by Rureal xtask content. Do not edit.' -cnotmatch $script:ReleaseGeneratedHeader -or
    'output.push_str("// @generated by rureal-codegen.");' -cmatch $script:ReleaseGeneratedHeader) {
    throw 'Generated header must distinguish generated Rust from the generator source.'
}
Write-Host 'Release rule examples only. Git integration and target behavior were not exercised.'
