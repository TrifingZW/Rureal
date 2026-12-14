#Requires -Version 7.0
<#
.SYNOPSIS
    M6-05 source and Git index precheck. No output files, cleanup or builds.
.DESCRIPTION
    Read production declarations and consumers from the plugin working tree.
    Check tracked output in that plugin's Git index (including force-added files),
    not the parent project's gitlink or ignored local build products. A missing
    input or a Git error is fatal. Run on the release checkout before collecting
    target evidence; this never promotes a target to Passed.
#>
[CmdletBinding()]
param(
    [string] $PluginRoot = (Join-Path $PSScriptRoot '../..')
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'RurealReleaseContract.ps1')
$Root = (Get-Item -LiteralPath $PluginRoot -Force).FullName
$ReadSource = { param([string] $File) [IO.File]::ReadAllText((Join-Path $Root $File)) }

function Get-ReleaseGitPaths([string[]] $Arguments, [switch] $AllowNoMatch) {
    # NUL-delimited paths survive spaces, quotes and newlines. Never feed a
    # human-oriented summary of Git output to the release gate.
    $Info = [Diagnostics.ProcessStartInfo]::new()
    $Info.UseShellExecute = $false
    $Info.RedirectStandardOutput = $true
    $Info.RedirectStandardError = $true
    $Info.StandardOutputEncoding = [Text.UTF8Encoding]::new($false, $true)
    $Info.Environment['GIT_TERMINAL_PROMPT'] = '0'
    $Info.Environment['GIT_NO_LAZY_FETCH'] = '1'
    $Info.FileName = 'git'
    if (Get-Command rtk -CommandType Application -ErrorAction SilentlyContinue) {
        $Info.FileName = 'rtk'
        $Info.ArgumentList.Add('proxy')
        $Info.ArgumentList.Add('git')
    }
    foreach ($Arg in (@('--no-pager', '--no-optional-locks', '-C', $Root) + $Arguments)) {
        $Info.ArgumentList.Add($Arg)
    }
    $Process = [Diagnostics.Process]::Start($Info)
    try {
        $Output = $Process.StandardOutput.ReadToEndAsync()
        $Errors = $Process.StandardError.ReadToEndAsync()
        $Process.WaitForExit()
        $Text = $Output.GetAwaiter().GetResult()
        $Detail = $Errors.GetAwaiter().GetResult()
        if ($AllowNoMatch -and $Process.ExitCode -eq 1 -and !$Text -and !$Detail) { return }
        if ($Process.ExitCode -ne 0 -or $Detail) {
            throw "Git $($Arguments[0]) failed (exit $($Process.ExitCode)): $Detail"
        }
        if (!$Text -or !$Text.EndsWith("`0", [StringComparison]::Ordinal)) {
            throw "Git $($Arguments[0]): missing or truncated NUL-delimited file list."
        }
        return $Text.Substring(0, $Text.Length - 1).Split([char] 0)
    } finally {
        $Process.Dispose()
    }
}

$Versions = Get-ReleaseVersions $ReadSource
$StageOptions = & $ReadSource 'Rust/xtask/src/options.rs'
$Declared = @('README.md', 'README.zh-CN.md', 'Docs/Abi-Contract.zh-CN.md',
    'Templates/Blank/README.md', 'Templates/RustOnly/README.md')
foreach ($Document in $Declared) {
    $Markdown = & $ReadSource $Document
    Assert-ReleaseDocument $Document $Markdown $Versions
    if ($Document -cne 'Docs/Abi-Contract.zh-CN.md') {
        Assert-ReleaseStageExample $Document $Markdown $StageOptions
    }
}

$Tracked = @(Get-ReleaseGitPaths -Arguments @('ls-files', '-z', '--cached', '--', '.'))
if ($Tracked -cnotcontains 'Rureal.uplugin') {
    throw "${Root}: missing Rureal.uplugin in Git index. Use the plugin checkout, not an empty gitlink/export."
}
foreach ($File in $Tracked) { Assert-ReleaseTrackedPath $File }
# Reject a second version table in any other tracked document. The canonical
# tables above still carry every key exactly once.
foreach ($File in $Tracked) {
    if ($File -cnotmatch '\.md$' -or $Declared -ccontains $File) { continue }
    Assert-ReleaseDocumentMirror $File (& $ReadSource $File) $Versions
}
# Catch renamed bindings/catalogs in the index even if the working copy differs.
$Generated = @(Get-ReleaseGitPaths -AllowNoMatch -Arguments @('grep', '--cached', '--no-color', '-I', '-l', '-z', '-E',
    '-e', $script:ReleaseGeneratedHeader, '--', '*.rs'))
if ($Generated.Count) { throw "Tracked generated Rust source: $($Generated -join ', ')" }

# Source edits need not be staged for this precheck. Include new non-ignored
# native files, but never traverse build directories or other plugins.
$Native = @(Get-ReleaseGitPaths -Arguments @('ls-files', '-z', '--cached', '--others', '--exclude-standard', '--', 'Source', 'Templates'))
$Includes = @{}
foreach ($File in $Native) {
    if ($File -notmatch '\.(h|hpp|hxx|c|cpp|cc|cxx|mm|ixx|inl|ipp)$') { continue }
    $Source = & $ReadSource $File
    Assert-ReleaseRegistrations $File $Source
    if ($File -cmatch '^Source/[^/]+/Private/Binds/[^/]+\.cpp$') {
        foreach ($Include in [regex]::Matches($Source, '(?m)^\s*#include\s+"[^"]*/rureal-core/([^"/]+\.inl)"')) {
            $Name = $Include.Groups[1].Value
            # Forward frames also expand the same file for slot IDs and failure codes.
            if ($Name -ceq 'forward_frame_abi.inl') { $Includes[$Name] = $File }
            elseif ($Name -cmatch '^(keyed|reflection)_bindings_') {
                Add-ReleaseIdentity $Includes 'native binding include' $Name $File
            }
        }
    }
}

# Reconcile the build.rs inputs with the directory and native registration
# includes. A deleted sheet, an unconsumed new one or an empty family is fatal.
$Core = 'Rust/crates/rureal-core'
$Build = & $ReadSource "$Core/build.rs"
$Inputs = @{}
foreach ($Match in [regex]::Matches($Build, '(?m)^\s*(?:const SCHEMA:\s*&str\s*=\s*)?"((?:forward_frame_abi|(?:keyed|reflection)_bindings_\w+)\.inl)"[,;]')) {
    Add-ReleaseIdentity $Inputs 'build.rs binding input' $Match.Groups[1].Value 'rureal-core/build.rs'
}
$Schemas = [ordered] @{}
foreach ($Sheet in (Get-ChildItem -LiteralPath (Join-Path $Root $Core) -File -Filter '*.inl' | Sort-Object Name)) {
    if ($Sheet.Name -cmatch '^(forward_frame_abi|(keyed|reflection)_bindings_.+)\.inl$') {
        $Schemas.Add($Sheet.Name, [IO.File]::ReadAllText($Sheet.FullName))
    }
}
foreach ($Pattern in @('forward_frame_abi.inl', 'keyed_bindings_*.inl', 'reflection_bindings_*.inl')) {
    if (!($Schemas.Keys -clike $Pattern)) { throw "Missing rureal-core schema family: $Pattern" }
}
foreach ($Name in (@($Schemas.Keys) + @($Inputs.Keys) + @($Includes.Keys))) {
    if ($Schemas.Keys -cnotcontains $Name -or $Inputs.Keys -cnotcontains $Name -or $Includes.Keys -cnotcontains $Name) {
        throw "${Name}: expected one shared binding schema consumed by both rureal-core/build.rs and native Binds."
    }
}
$BindingCount = Assert-ReleaseBindings $Schemas
$Summary = foreach ($Key in $Versions.Keys) { "$Key=$($Versions[$Key])" }
Write-Host "Release declarations: $($Summary -join ', '); $BindingCount bindings; $($Tracked.Count) tracked paths."
Write-Host 'Source/index precheck only. No build, runtime or target evidence collected.'
