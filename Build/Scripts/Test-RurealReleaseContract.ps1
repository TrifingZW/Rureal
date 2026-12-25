#requires -Version 7.0
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# Git exit codes are checked explicitly so failures get contract-specific messages.
$PSNativeCommandUseErrorActionPreference = $false

# Read-only release contract precheck. It inspects source declarations and the
# Git index only: no build, deploy, or release certification is performed.

function Fail {
    param([Parameter(Mandatory)][string]$Message)
    throw $Message
}

function Resolve-PluginRoot {
    $root = [System.IO.Path]::GetFullPath(
        [System.IO.Path]::Combine($PSScriptRoot, '..', '..'))
    if (-not (Test-Path -LiteralPath $root -PathType Container)) {
        Fail "Cannot resolve plugin root from '$PSScriptRoot'."
    }
    return $root
}

function Read-RequiredText {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string]$RelativePath
    )
    $path = [System.IO.Path]::Combine($Root, $RelativePath)
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        Fail "Missing required input: $RelativePath"
    }
    $text = [System.IO.File]::ReadAllText($path)
    if ([string]::IsNullOrEmpty($text)) {
        Fail "Required input is empty: $RelativePath"
    }
    return $text
}

function Read-RequiredMatch {
    param(
        [Parameter(Mandatory)][string]$Text,
        [Parameter(Mandatory)][string]$Pattern,
        [Parameter(Mandatory)][string]$Description
    )
    $found = [System.Text.RegularExpressions.Regex]::Matches(
        $Text,
        $Pattern,
        [System.Text.RegularExpressions.RegexOptions]::Multiline)
    if ($found.Count -ne 1) {
        Fail "Expected exactly one $Description declaration; found $($found.Count)."
    }
    return $found[0].Groups[1].Value
}

function Read-ScriptTypes {
    param([Parameter(Mandatory)][string]$Text)
    $prefix = 'RUREAL_SCRIPT_TYPE('
    $rows = [System.Collections.Generic.List[object]]::new()
    $seenKinds = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    $seenTags = [System.Collections.Generic.HashSet[int]]::new()
    $lineNumber = 0

    foreach ($rawLine in ($Text -split '\r?\n')) {
        $lineNumber++
        $line = $rawLine.Trim()
        if ($line.Length -eq 0 -or $line.StartsWith('//')) { continue }
        if (-not ($line.StartsWith($prefix) -and $line.EndsWith(')'))) {
            Fail "Invalid script type row at script_types.inl line ${lineNumber}: $line"
        }

        $inner = $line.Substring($prefix.Length, $line.Length - $prefix.Length - 1)
        $fields = $inner.Split(',', [System.StringSplitOptions]::TrimEntries)
        if ($fields.Length -ne 5) {
            Fail "script_types.inl line ${lineNumber} must have 5 fields (kind, constant, wire tag, reflection name, aliases); found $($fields.Length): $line"
        }

        $kind = $fields[0]
        $constant = $fields[1]
        $tagText = $fields[2]
        $reflection = $fields[3]
        $aliases = $fields[4]
        if ($kind -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
            Fail "script_types.inl line ${lineNumber} has an invalid kind '$kind'."
        }
        if ($constant -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
            Fail "script_types.inl line ${lineNumber} has an invalid constant '$constant'."
        }
        $tag = 0
        if (-not [int]::TryParse($tagText, [ref]$tag) -or $tag -le 0) {
            Fail "script_types.inl line ${lineNumber} has an invalid wire tag '$tagText'."
        }
        if ($reflection.Length -lt 2 -or -not $reflection.StartsWith('"') -or -not $reflection.EndsWith('"')) {
            Fail "script_types.inl line ${lineNumber} must quote the reflection name."
        }
        if ($aliases.Length -lt 2 -or -not $aliases.StartsWith('"') -or -not $aliases.EndsWith('"')) {
            Fail "script_types.inl line ${lineNumber} must quote the aliases."
        }
        if (-not $seenKinds.Add($kind)) {
            Fail "Duplicate script type kind '$kind' in script_types.inl line ${lineNumber}."
        }
        if (-not $seenTags.Add($tag)) {
            Fail "Duplicate script type wire tag $tag in script_types.inl line ${lineNumber}."
        }

        $rows.Add([pscustomobject]@{
            Kind = $kind
            Constant = $constant
            Tag = $tag
            ReflectionName = $reflection.Substring(1, $reflection.Length - 2)
            Aliases = $aliases.Substring(1, $aliases.Length - 2)
        })
    }

    if ($rows.Count -eq 0) {
        Fail 'script_types.inl defines no script type rows.'
    }
    return ,$rows
}

function Read-TypeCapabilities {
    param(
        [Parameter(Mandatory)][string]$Text,
        [Parameter(Mandatory)][System.Collections.Generic.HashSet[string]]$ScriptKinds
    )
    $capabilityPrefix = 'RUREAL_TYPE_CAPABILITY('
    $kindsPrefix = 'RUREAL_TYPE_CAPABILITIES('
    $capabilities = [System.Collections.Generic.Dictionary[string, int]]::new([System.StringComparer]::Ordinal)
    $bits = [System.Collections.Generic.Dictionary[int, string]]::new()
    $kindRows = [System.Collections.Generic.Dictionary[string, string[]]]::new([System.StringComparer]::Ordinal)
    $lineNumber = 0

    foreach ($rawLine in ($Text -split '\r?\n')) {
        $lineNumber++
        $line = $rawLine.Trim()
        if ($line.Length -eq 0 -or $line.StartsWith('//')) { continue }

        if ($line.StartsWith($capabilityPrefix) -and $line.EndsWith(')')) {
            $inner = $line.Substring($capabilityPrefix.Length, $line.Length - $capabilityPrefix.Length - 1)
            $fields = $inner.Split(',', [System.StringSplitOptions]::TrimEntries)
            if ($fields.Length -ne 3) {
                Fail "type_capabilities.inl line ${lineNumber} must have 3 fields (name, bit, label): $line"
            }
            $name = $fields[0]
            if ($name -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
                Fail "type_capabilities.inl line ${lineNumber} has an invalid capability name '$name'."
            }
            $bit = 0
            if (-not [int]::TryParse($fields[1], [System.Globalization.NumberStyles]::None,
                    [System.Globalization.CultureInfo]::InvariantCulture, [ref]$bit)) {
                Fail "type_capabilities.inl line ${lineNumber} has an invalid capability bit '$($fields[1])'."
            }
            if ($bit -lt 1 -or $bit -ge 16) {
                Fail "type_capabilities.inl line ${lineNumber} capability bit $bit must be between 1 and 15."
            }
            $label = $fields[2]
            if ($label.Length -lt 2 -or -not $label.StartsWith('"') -or -not $label.EndsWith('"')) {
                Fail "type_capabilities.inl line ${lineNumber} must quote the capability label."
            }
            if ($capabilities.ContainsKey($name)) {
                Fail "Duplicate type capability name '$name' in type_capabilities.inl line ${lineNumber}."
            }
            if ($bits.ContainsKey($bit)) {
                Fail "Type capability bit $bit is shared by '$($bits[$bit])' and '$name' in type_capabilities.inl line ${lineNumber}."
            }
            $capabilities.Add($name, $bit)
            $bits.Add($bit, $name)
            continue
        }

        if ($line.StartsWith($kindsPrefix) -and $line.EndsWith(')')) {
            $inner = $line.Substring($kindsPrefix.Length, $line.Length - $kindsPrefix.Length - 1)
            $comma = $inner.IndexOf(',')
            if ($comma -lt 0) {
                Fail "type_capabilities.inl line ${lineNumber} must contain kind and capability names: $line"
            }
            $kind = $inner.Substring(0, $comma).Trim()
            $expression = $inner.Substring($comma + 1).Trim()
            if ($kind -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
                Fail "type_capabilities.inl line ${lineNumber} has an invalid kind '$kind'."
            }
            if ($kindRows.ContainsKey($kind)) {
                Fail "Duplicate type capability kind '$kind' in type_capabilities.inl line ${lineNumber}."
            }

            $names = [System.Collections.Generic.List[string]]::new()
            if ($expression -ne '0') {
                $seenNames = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
                foreach ($rawName in $expression.Split('|', [System.StringSplitOptions]::TrimEntries)) {
                    if ($rawName -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
                        Fail "type_capabilities.inl line ${lineNumber} has an invalid capability reference '$rawName'."
                    }
                    if (-not $seenNames.Add($rawName)) {
                        Fail "Type capability '$rawName' is repeated for kind '$kind' in type_capabilities.inl line ${lineNumber}."
                    }
                    $names.Add($rawName)
                }
            }
            $kindRows.Add($kind, $names.ToArray())
            continue
        }

        Fail "Invalid type capability row at type_capabilities.inl line ${lineNumber}: $line"
    }

    if ($capabilities.Count -eq 0) {
        Fail 'type_capabilities.inl defines no capability bits.'
    }
    if ($kindRows.Count -eq 0) {
        Fail 'type_capabilities.inl defines no per-kind capability rows.'
    }

    foreach ($entry in $kindRows.GetEnumerator()) {
        foreach ($name in $entry.Value) {
            if (-not $capabilities.ContainsKey($name)) {
                Fail "type_capabilities.inl kind '$($entry.Key)' references undefined capability '$name'."
            }
        }
    }
    foreach ($kind in $ScriptKinds) {
        if (-not $kindRows.ContainsKey($kind)) {
            Fail "type_capabilities.inl is missing a capability row for script type kind '$kind'."
        }
    }
    foreach ($kind in $kindRows.Keys) {
        if (-not $ScriptKinds.Contains($kind)) {
            Fail "type_capabilities.inl defines capabilities for unknown script type kind '$kind'."
        }
    }

    return [pscustomobject]@{
        CapabilityCount = $capabilities.Count
        KindCount = $kindRows.Count
    }
}

function Read-EmbeddedResources {
    param(
        [Parameter(Mandatory)][string]$CsprojPath,
        [Parameter(Mandatory)][string]$Text
    )
    try {
        $document = [xml]$Text
    }
    catch {
        Fail "Invalid project XML in '$CsprojPath': $($_.Exception.Message)"
    }

    $resources = [System.Collections.Generic.Dictionary[string, string]]::new(
        [System.StringComparer]::OrdinalIgnoreCase)
    $projectDirectory = [System.IO.Path]::GetDirectoryName($CsprojPath)
    foreach ($node in $document.SelectNodes('//EmbeddedResource')) {
        $include = $node.GetAttribute('Include')
        $logicalName = $node.GetAttribute('LogicalName')
        if ([string]::IsNullOrWhiteSpace($include) -or [string]::IsNullOrWhiteSpace($logicalName)) {
            Fail "EmbeddedResource in RurealGlue.ubtplugin.csproj must specify Include and LogicalName."
        }
        $fullPath = [System.IO.Path]::GetFullPath(
            [System.IO.Path]::Combine($projectDirectory, $include))
        if ($resources.ContainsKey($fullPath)) {
            Fail "Duplicate EmbeddedResource '$include' in RurealGlue.ubtplugin.csproj."
        }
        $resources.Add($fullPath, $logicalName)
    }
    return $resources
}

function Get-TrackedPluginPaths {
    param([Parameter(Mandatory)][string]$PluginRoot)
    if ($null -eq (Get-Command git -ErrorAction SilentlyContinue)) {
        Fail 'Git is unavailable; the Git index check is a required input.'
    }

    $rootOutput = @(& git -C $PluginRoot rev-parse --show-toplevel 2>$null)
    if ($LASTEXITCODE -ne 0 -or $rootOutput.Count -eq 0) {
        Fail "Git index is unavailable for '$PluginRoot'."
    }
    $gitRoot = [System.IO.Path]::GetFullPath(([string]$rootOutput[-1]).Trim())
    $relativePlugin = [System.IO.Path]::GetRelativePath($gitRoot, $PluginRoot)
    $prefix = ''
    if ($relativePlugin -ne '.' -and -not [string]::IsNullOrEmpty($relativePlugin)) {
        $prefix = ($relativePlugin -replace '\\', '/').TrimEnd('/') + '/'
    }

    $lines = @(& git -C $PluginRoot -c core.quotepath=false ls-files 2>$null)
    if ($LASTEXITCODE -ne 0) {
        Fail "git ls-files failed for '$PluginRoot'."
    }

    $paths = [System.Collections.Generic.List[string]]::new()
    foreach ($line in $lines) {
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        $normalized = ([string]$line) -replace '\\', '/'
        if ($prefix.Length -gt 0) {
            if (-not $normalized.StartsWith($prefix, [System.StringComparison]::Ordinal)) { continue }
            $normalized = $normalized.Substring($prefix.Length)
        }
        $paths.Add($normalized)
    }
    return ,$paths
}

function Assert-GitIgnore {
    param(
        [Parameter(Mandatory)][string]$PluginRoot,
        [Parameter(Mandatory)][string[]]$Samples
    )
    foreach ($sample in $Samples) {
        & git -C $PluginRoot check-ignore -q --no-index -- $sample
        if ($LASTEXITCODE -ne 0) {
            Fail ".gitignore does not ignore generated path '$sample'."
        }
    }
}

function Get-Sha256Text {
    param([Parameter(Mandatory)][byte[]]$Bytes)
    $digest = [System.Security.Cryptography.SHA256]::HashData($Bytes)
    return 'sha256:' + [System.Convert]::ToHexString($digest).ToLowerInvariant()
}

function Assert-ReflectionIdentity {
    param(
        [Parameter(Mandatory)][string]$ReflectionDirectory,
        [Parameter(Mandatory)][string]$SchemaIdentityFile,
        [Parameter(Mandatory)][int]$SchemaVersion,
        [Parameter(Mandatory)][int]$IrVersion,
        [Parameter(Mandatory)][string]$ExporterVersion
    )
    $schemaPath = [System.IO.Path]::Combine($ReflectionDirectory, $SchemaIdentityFile)
    if (-not (Test-Path -LiteralPath $schemaPath)) {
        return
    }
    if (-not (Test-Path -LiteralPath $schemaPath -PathType Leaf)) {
        Fail "Schema identity path is not a file: $schemaPath"
    }

    try {
        $identity = [System.IO.File]::ReadAllText($schemaPath) | ConvertFrom-Json -AsHashtable
    }
    catch {
        Fail "Invalid JSON in ${SchemaIdentityFile}: $($_.Exception.Message)"
    }
    foreach ($field in 'schemaVersion', 'irVersion', 'exporterVersion', 'hash', 'shards') {
        if (-not $identity.ContainsKey($field)) {
            Fail "$SchemaIdentityFile is missing '$field'."
        }
    }

    try {
        $actualSchema = [int64]$identity['schemaVersion']
        $actualIr = [int64]$identity['irVersion']
    }
    catch {
        Fail "$SchemaIdentityFile has non-numeric version fields."
    }
    if ($actualSchema -ne $SchemaVersion) {
        Fail "$SchemaIdentityFile schemaVersion $actualSchema does not match declared $SchemaVersion."
    }
    if ($actualIr -ne $IrVersion) {
        Fail "$SchemaIdentityFile irVersion $actualIr does not match declared $IrVersion."
    }
    if (-not [string]::Equals([string]$identity['exporterVersion'], $ExporterVersion,
            [System.StringComparison]::Ordinal)) {
        Fail "$SchemaIdentityFile exporterVersion '$($identity['exporterVersion'])' does not match declared '$ExporterVersion'."
    }
    $aggregateHash = [string]$identity['hash']
    if ($aggregateHash -notmatch '^sha256:[0-9a-f]{64}$') {
        Fail "$SchemaIdentityFile hash '$aggregateHash' is not a sha256 digest."
    }
    if (-not $identity.ContainsKey('identity') -or $identity['identity'] -isnot [hashtable]) {
        Fail "$SchemaIdentityFile is missing the full target identity block."
    }
    $schemaIdentity = $identity['identity']
    foreach ($field in 'version', 'target', 'targetType', 'configuration', 'platform', 'architecture') {
        $value = [string]$schemaIdentity[$field]
        if ([string]::IsNullOrWhiteSpace($value)) {
            Fail "$SchemaIdentityFile identity is missing '$field'."
        }
    }
    if ($schemaIdentity['targetType'] -notin @('Editor', 'Game', 'Client', 'Server', 'Program')) {
        Fail "$SchemaIdentityFile identity has unsupported targetType '$($schemaIdentity['targetType'])'."
    }

    $shardList = @($identity['shards'])
    if ($shardList.Count -eq 0) {
        Fail "$SchemaIdentityFile lists no shards."
    }
    $hashesByName = [System.Collections.Generic.Dictionary[string, string]]::new(
        [System.StringComparer]::Ordinal)
    foreach ($shard in $shardList) {
        if ($shard -isnot [hashtable] -or -not $shard.ContainsKey('name') -or -not $shard.ContainsKey('hash')) {
            Fail "$SchemaIdentityFile has a shard entry without name and hash."
        }
        $name = [string]$shard['name']
        $hash = [string]$shard['hash']
        if ([string]::IsNullOrWhiteSpace($name) -or [System.IO.Path]::GetFileName($name) -ne $name) {
            Fail "$SchemaIdentityFile has an invalid shard name '$name'."
        }
        if ($hash -notmatch '^sha256:[0-9a-f]{64}$') {
            Fail "$SchemaIdentityFile shard '$name' hash '$hash' is not a sha256 digest."
        }
        $shardPath = [System.IO.Path]::Combine($ReflectionDirectory, $name)
        if (-not (Test-Path -LiteralPath $shardPath -PathType Leaf)) {
            Fail "Shard '$name' listed by $SchemaIdentityFile is missing."
        }
        $actualHash = Get-Sha256Text ([System.IO.File]::ReadAllBytes($shardPath))
        if (-not [string]::Equals($actualHash, $hash, [System.StringComparison]::Ordinal)) {
            Fail "Shard '$name' hash $actualHash does not match $SchemaIdentityFile entry $hash."
        }
        if ($hashesByName.ContainsKey($name)) {
            Fail "$SchemaIdentityFile lists shard '$name' more than once."
        }
        $hashesByName.Add($name, $hash)
    }

    $orderedNames = [string[]]$hashesByName.Keys
    [System.Array]::Sort($orderedNames, [System.StringComparer]::Ordinal)
    $aggregate = [System.Text.StringBuilder]::new()
    foreach ($name in $orderedNames) {
        [void]$aggregate.Append($name).Append([char]0).Append($hashesByName[$name]).Append("`n")
    }
    $expectedHash = Get-Sha256Text ([System.Text.Encoding]::UTF8.GetBytes($aggregate.ToString()))
    if (-not [string]::Equals($expectedHash, $aggregateHash, [System.StringComparison]::Ordinal)) {
        Fail "$SchemaIdentityFile hash $aggregateHash does not match computed aggregate $expectedHash."
    }
}

function Assert-GeneratedArtifacts {
    param(
        [Parameter(Mandatory)][string[]]$Roots,
        [Parameter(Mandatory)][string]$TrackedRoot,
        [Parameter(Mandatory)][AllowEmptyCollection()][System.Collections.Generic.HashSet[string]]$TrackedPaths
    )
    $markerPattern = '(?i)\babi[_-]?fingerprint\b'
    $declarationPattern = '(?im)^\s*(?://|/\*|\*|#).*\b(generated|auto-generated|do not edit)\b'
    $codeExtensions = @('.inl', '.cpp', '.h', '.hpp', '.rs', '.c')
    foreach ($root in $Roots) {
        $generatedDirectory = [System.IO.Path]::Combine($root, 'Intermediate', 'Rureal', 'Generated')
        if (-not (Test-Path -LiteralPath $generatedDirectory)) {
            continue
        }
        if (-not (Test-Path -LiteralPath $generatedDirectory -PathType Container)) {
            Fail "Generated output path is not a directory: $generatedDirectory"
        }

        foreach ($file in @(Get-ChildItem -LiteralPath $generatedDirectory -Recurse -File)) {
            $trackedRelative = [System.IO.Path]::GetRelativePath($TrackedRoot, $file.FullName) -replace '\\', '/'
            if (-not $trackedRelative.StartsWith('..') -and $TrackedPaths.Contains($trackedRelative)) {
                Fail "Generated artifact is tracked in the Git index: $trackedRelative"
            }
            if ($file.Extension -notin $codeExtensions) { continue }

            $content = [System.IO.File]::ReadAllText($file.FullName)
            if ($content -notmatch $markerPattern) { continue }
            if ($content -notmatch $declarationPattern) {
                $display = [System.IO.Path]::GetRelativePath($root, $file.FullName) -replace '\\', '/'
                Fail "Generated artifact '$display' has a fingerprint marker but no generated-source declaration."
            }
        }
    }
}

function Assert-RequiredFiles {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string[]]$RelativePaths
    )
    $missing = [System.Collections.Generic.List[string]]::new()
    foreach ($relative in $RelativePaths) {
        $path = [System.IO.Path]::Combine($Root, $relative)
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            $missing.Add($relative)
        }
    }
    if ($missing.Count -gt 0) {
        Fail ("Required files are missing:`n  " + ($missing -join "`n  "))
    }
}

function Assert-VersionTables {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][System.Collections.IDictionary]$Contracts
    )
    $files = @(
        'README.md',
        'README.zh-CN.md',
        'Templates/Blank/README.md',
        'Templates/RustOnly/README.md',
        'Docs/Abi-Contract.zh-CN.md'
    )
    $keys = @('host-abi', 'class-abi', 'type-abi', 'reflection-schema', 'reflection-ir')
    $problems = [System.Collections.Generic.List[string]]::new()
    foreach ($relative in $files) {
        $text = Read-RequiredText $Root $relative
        foreach ($key in $keys) {
            $pattern = '(?m)^[ \t]*\|[ \t]*`?' + [System.Text.RegularExpressions.Regex]::Escape($key) +
                '`?[ \t]*\|[ \t]*`?(\d+)`?[ \t]*\|'
            $matches = [System.Text.RegularExpressions.Regex]::Matches($text, $pattern)
            if ($matches.Count -ne 1) {
                $problems.Add("$relative`: expected exactly one '$key' version row; found $($matches.Count)")
                continue
            }
            $actual = [int]$matches[0].Groups[1].Value
            $expected = [int]$Contracts[$key]
            if ($actual -ne $expected) {
                $problems.Add("$relative`: $key is '$actual' but source declares '$expected'")
            }
        }
    }
    if ($problems.Count -gt 0) {
        Fail ("Documentation version drift:`n  " + ($problems -join "`n  "))
    }
}

function Assert-TransitionEntries {
    param([Parameter(Mandatory)][string]$Root)
    $relative = 'Docs/Abi-Contract.zh-CN.md'
    $text = Read-RequiredText $Root $relative
    if ($text -notmatch '(?m)^##[ \t]+发布检查[ \t]*\r?$') {
        Fail "$relative is missing the '## 发布检查' heading required by README anchor #发布检查."
    }
    $keys = @()
    $retiredKeys = @(
        'ir-legacy-schema-v2',
        'core-legacy-conversion-api',
        'objectptr-raw',
        'path-hot-path',
        'bind-rsscript-per-kind-exports'
    )
    foreach ($key in $keys) {
        $pattern = '(?m)^[ \t]*\|[ \t]*`' + [System.Text.RegularExpressions.Regex]::Escape($key) +
            '`[ \t]*\|[ \t]*`?([^|`]+?)`?[ \t]*\|'
        $matches = [System.Text.RegularExpressions.Regex]::Matches($text, $pattern)
        if ($matches.Count -ne 1) {
            Fail "$relative`: expected exactly one transition row for '$key'; found $($matches.Count)."
        }
        $status = $matches[0].Groups[1].Value.Trim()
        if (-not [string]::Equals($status, 'Present / Not removed',
                [System.StringComparison]::Ordinal)) {
            Fail "$relative`: transition '$key' must remain 'Present / Not removed'; found '$status'."
        }
    }
    foreach ($key in $retiredKeys) {
        $pattern = '(?m)^[ \t]*\|[ \t]*`' + [System.Text.RegularExpressions.Regex]::Escape($key) + '`[ \t]*\|'
        if ([System.Text.RegularExpressions.Regex]::IsMatch($text, $pattern)) {
            Fail "$relative`: retired transition '$key' must be removed after its evidence landed."
        }
    }
}

function Read-LegacyPerKindBaseline {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string]$RelativePath
    )
    $text = Read-RequiredText $Root $RelativePath
    $entries = [System.Collections.Generic.Dictionary[string, object]]::new(
        [System.StringComparer]::Ordinal)
    $lineNumber = 0
    foreach ($rawLine in ($text -split '\r?\n')) {
        $lineNumber++
        $line = $rawLine.Trim()
        if ($line.Length -eq 0 -or $line.StartsWith('#')) { continue }

        $fields = $line.Split('|')
        if ($fields.Length -ne 3) {
            Fail "$RelativePath line ${lineNumber} must have 3 pipe-separated fields (Binder|Function|Key): $line"
        }
        $binder = $fields[0]
        $function = $fields[1]
        $key = $fields[2]
        if ($binder -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
            Fail "$RelativePath line ${lineNumber} has an invalid binder '$binder'."
        }
        if ($function -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
            Fail "$RelativePath line ${lineNumber} has an invalid function name '$function'."
        }
        if ($key -notmatch '^[A-Za-z0-9_]+$') {
            Fail "$RelativePath line ${lineNumber} has an invalid key '$key'."
        }

        $symbol = "$binder::$function"
        if ($entries.ContainsKey($symbol)) {
            Fail "$RelativePath line ${lineNumber} duplicates baseline entry '$symbol'."
        }
        $entries.Add($symbol, [pscustomobject]@{
            Binder = $binder
            Function = $function
            Key = $key
            Line = $lineNumber
        })
    }
    # An empty baseline is valid after all legacy per-kind rows are retired.
    return $entries
}

function Test-IsGenericRsscriptPrimitive {
    param([Parameter(Mandatory)][string]$FunctionName)
    if ($FunctionName.StartsWith('ValueCodec', [System.StringComparison]::Ordinal)) {
        return $true
    }
    if ($FunctionName -cmatch '^RegisterScript[A-Za-z0-9_]*$') {
        return $true
    }
    if ($FunctionName -cin @('GetReflectionGeneration', 'InvokeParent', 'CallInterfaceFunction', 'ReplacePathValue')) {
        return $true
    }
    return $FunctionName -cmatch '^(?:GetHandleRegistry[A-Za-z0-9_]*|(?:Resolve|Validate)[A-Za-z0-9_]*Handle)$'
}

function Read-RsscriptBindingRows {
    param([Parameter(Mandatory)][string]$Root)
    $coreDirectory = [System.IO.Path]::Combine($Root, 'Rust', 'crates', 'rureal-core')
    if (-not (Test-Path -LiteralPath $coreDirectory -PathType Container)) {
        Fail 'Missing binding directory: Rust/crates/rureal-core'
    }
    $files = [System.Collections.Generic.List[System.IO.FileInfo]]::new()
    foreach ($file in @(Get-ChildItem -LiteralPath $coreDirectory -File -Filter 'keyed_bindings_rsscript*.inl' | Sort-Object Name)) {
        $files.Add($file)
    }
    if ($files.Count -eq 0) {
        Fail 'No keyed_bindings_rsscript*.inl files were found under Rust/crates/rureal-core.'
    }

    $bindDirectory = [System.IO.Path]::Combine($Root, 'Source', 'Rureal', 'Private', 'Binds')
    if (Test-Path -LiteralPath $bindDirectory -PathType Container) {
        foreach ($file in @(Get-ChildItem -LiteralPath $bindDirectory -File -Filter 'Bind_RsScript*.cpp' | Sort-Object Name)) {
            $files.Add($file)
        }
    }

    $rowPattern = '^\s*(RUREAL_(?:KEYED_BINDING|REQUIRED_REGISTRATION|PUBLISHED_BINDING))\s*\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*,\s*([A-Za-z_][A-Za-z0-9_]*)\s*,\s*"([^"]+)"'
    $rowStartPattern = '^\s*RUREAL_(?:KEYED_BINDING|REQUIRED_REGISTRATION|PUBLISHED_BINDING)\s*\('
    $rows = [System.Collections.Generic.List[object]]::new()
    foreach ($file in $files) {
        $relative = [System.IO.Path]::GetRelativePath($Root, $file.FullName) -replace '\\', '/'
        $lineNumber = 0
        foreach ($rawLine in [System.IO.File]::ReadAllLines($file.FullName)) {
            $lineNumber++
            $line = $rawLine.Trim()
            if ($line.Length -eq 0 -or $line.StartsWith('//') -or $line.StartsWith('#')) { continue }

            $match = [System.Text.RegularExpressions.Regex]::Match($rawLine, $rowPattern)
            if (-not $match.Success) {
                if ($line -cmatch $rowStartPattern) {
                    Fail "Unparseable legacy binding row at ${relative}:${lineNumber}: $line"
                }
                continue
            }
            $binder = $match.Groups[2].Value
            $function = $match.Groups[3].Value
            $key = $match.Groups[4].Value
            if (Test-IsGenericRsscriptPrimitive $function) { continue }
            $rows.Add([pscustomobject]@{
                Source = $relative
                Line = $lineNumber
                Macro = $match.Groups[1].Value
                Binder = $binder
                Function = $function
                Key = $key
            })
        }
    }
    return ,$rows
}

function Assert-LegacyPerKindBaseline {
    param([Parameter(Mandatory)][string]$Root)
    $baselineRelative = 'Build/Scripts/RurealLegacyPerKindBaseline.txt'
    $baseline = Read-LegacyPerKindBaseline $Root $baselineRelative
    $rows = Read-RsscriptBindingRows $Root
    $problems = [System.Collections.Generic.List[string]]::new()
    $seen = [System.Collections.Generic.Dictionary[string, object]]::new(
        [System.StringComparer]::Ordinal)

    foreach ($row in $rows) {
        $symbol = "$($row.Binder)::$($row.Function)"
        $location = "$($row.Source):$($row.Line)"
        if ($seen.ContainsKey($symbol)) {
            $existing = $seen[$symbol]
            $problems.Add(
                "Duplicate legacy per-kind export/binding: $location $symbol ($($row.Key)) " +
                "conflicts with $($existing.Source):$($existing.Line).")
            continue
        }
        $seen.Add($symbol, $row)
        if (-not $baseline.ContainsKey($symbol)) {
            $problems.Add("Unexpected legacy per-kind export/binding: $location $symbol ($($row.Key))")
            continue
        }
        $expectedKey = $baseline[$symbol].Key
        if (-not [string]::Equals($row.Key, $expectedKey, [System.StringComparison]::Ordinal)) {
            $problems.Add(
                "Legacy per-kind baseline drift: $location $symbol key '$($row.Key)' " +
                "does not match baseline key '$expectedKey'.")
        }
    }
    # The baseline is empty after P4-3 retired all per-kind rows; missing baseline
    # entries do not fail, while any newly introduced non-exempt row does.
    if ($problems.Count -gt 0) {
        Fail ("Legacy per-kind export/binding anti-growth check failed (baseline $baselineRelative; updates require explicit review):`n  " + ($problems -join "`n  "))
    }
}

function Assert-BindingsWorkspaceManifest {
    param([Parameter(Mandatory)][string]$Root)
    $directory = [System.IO.Path]::Combine($Root, 'Intermediate', 'Rureal', 'Bindings')
    $indexPath = [System.IO.Path]::Combine($directory, 'RurealBindings.json')
    if (-not (Test-Path -LiteralPath $indexPath -PathType Leaf)) {
        return
    }
    try {
        $index = [System.IO.File]::ReadAllText($indexPath) | ConvertFrom-Json -AsHashtable
    }
    catch {
        Fail "Invalid JSON in ${indexPath}: $($_.Exception.Message)"
    }
    foreach ($field in 'schemaVersion', 'generatorVersion', 'reflectionSchemaVersion', 'irVersion',
        'exporterVersion', 'snapshotHash', 'abiFingerprint', 'identity', 'files') {
        if (-not $index.ContainsKey($field)) {
            Fail "${indexPath} is missing '$field'."
        }
    }
    if ([int64]$index['schemaVersion'] -ne 1) {
        Fail "${indexPath} schemaVersion must be 1; found $($index['schemaVersion'])."
    }
    foreach ($field in 'snapshotHash', 'abiFingerprint') {
        if ([string]$index[$field] -notmatch '^sha256:[0-9a-f]{64}$') {
            Fail "${indexPath} $field is not a sha256 digest."
        }
    }
    if ($index['identity'] -isnot [hashtable]) {
        Fail "${indexPath} is missing the full target identity block."
    }
    $identity = $index['identity']
    foreach ($field in 'version', 'target', 'targetType', 'configuration', 'platform', 'architecture') {
        if ([string]::IsNullOrWhiteSpace([string]$identity[$field])) {
            Fail "${indexPath} identity is missing '$field'."
        }
    }
    if ($identity['targetType'] -notin @('Editor', 'Game', 'Client', 'Server', 'Program')) {
        Fail "${indexPath} identity has unsupported targetType '$($identity['targetType'])'."
    }
    $files = $index['files']
    if ($files -isnot [hashtable] -or $files.Count -eq 0) {
        Fail "${indexPath} has no managed workspace file manifest."
    }
    foreach ($relative in @('Cargo.toml', 'RurealBindings.json', 'bindings/Cargo.toml',
        'bindings/src/lib.rs', 'bindings/src/abi.rs')) {
        if ($relative -ne 'RurealBindings.json' -and -not $files.ContainsKey($relative)) {
            Fail "${indexPath} file manifest does not list '$relative'."
        }
    }
    $rootPath = [System.IO.Path]::GetFullPath($directory).TrimEnd('\', '/')
    foreach ($relative in $files.Keys) {
        if (([string]$relative) -match '(^[\\/]|:|\.\.)') {
            Fail "${indexPath} lists an unsafe managed path '$relative'."
        }
        $path = [System.IO.Path]::GetFullPath([System.IO.Path]::Combine($directory, [string]$relative))
        if (-not $path.StartsWith($rootPath + [System.IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)) {
            Fail "${indexPath} managed path '$relative' escapes the workspace."
        }
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            Fail "${indexPath} managed file '$relative' is missing."
        }
        $actual = Get-Sha256Text ([System.IO.File]::ReadAllBytes($path))
        if (-not [string]::Equals($actual, [string]$files[$relative], [System.StringComparison]::OrdinalIgnoreCase)) {
            Fail "${indexPath} managed file '$relative' digest mismatch (expected $($files[$relative]), got $actual)."
        }
    }
    $abiPath = [System.IO.Path]::Combine($directory, 'bindings', 'src', 'abi.rs')
    $abiText = [System.IO.File]::ReadAllText($abiPath)
    if (-not $abiText.Contains('RUREAL_ABI_FINGERPRINT_NUL') -or
        $abiText.Contains('fn rureal_generated_abi_fingerprint') -or $abiText.Contains('no_mangle')) {
        Fail "${abiPath} does not match the workspace fingerprint contract."
    }
}

function Assert-GeneratedGlueContract {
    param([Parameter(Mandatory)][string]$Root)
    $required = @(
        'Rust/crates/rureal-codegen/src/render.rs',
        'Rust/crates/rureal-codegen/src/render/stats.rs',
        'Rust/crates/rureal-codegen/src/render/module.rs',
        'Rust/crates/rureal-codegen/src/render/types.rs',
        'Rust/crates/rureal-codegen/src/render_cpp.rs',
        'Rust/crates/rureal-codegen/src/workspace.rs',
        'Rust/crates/rureal-codegen/src/planning.rs',
        'Rust/crates/rureal-codegen/src/render/workspace.rs',
        'Rust/xtask/src/bindings.rs',
        'Rust/xtask/src/migrate.rs',
        'Rust/crates/rureal-codegen/src/model.rs',
        'Rust/crates/rureal-codegen/src/fingerprint.rs',
        'Rust/crates/rureal-ir/src/lib.rs',
        'Rust/crates/rureal-ir/src/module_manifest.rs',
        'Source/Rureal/Private/RsGeneratedGlue.cpp',
        'Source/Rureal/Public/Interop/RsGeneratedGlue.h',
        'Source/Rureal/Private/Runtime/RsModuleFingerprint.cpp',
        'Source/Rureal/Private/Runtime/RsModuleFingerprint.h',
        'Source/Rureal/Private/Runtime/RsRuntimeHost.cpp',
        'Source/Rureal/Private/Types/RsHandleRegistry.cpp',
        'Source/Rureal/Public/Interop/RsValueCodec.h',
        'Source/Rureal/Rureal.Build.cs',
        'Source/Rureal/Public/Interop/RsInterop.h',
        'Rust/crates/rureal-sys/capabilities.inl',
        'Rust/crates/rureal-sys/module_exports.inl',
        'Tests/Fixtures/Rust/rureal_test_fixtures/Cargo.toml',
        'Tests/Fixtures/Rust/rureal_test_fixtures/src/lib.rs',
        'Tests/Fixtures/Rust/rureal_benchmark/Cargo.toml',
        'Tests/Fixtures/Rust/rureal_benchmark/lib.rs',
        'Build/Scripts/Test-RurealAutomation.ps1',
        'Rureal.uplugin',
        'Source/RurealTests/RurealTests.Build.cs',
        'Source/RurealTests/Public/RurealTestsModule.h',
        'Source/RurealTests/Private/RurealTestsModule.cpp',
        'Source/RurealTests/Public/RsTestFixture.h',
        'Source/RurealTests/Private/RsTestFixture.cpp'
    )
    Assert-RequiredFiles $Root $required

    $sourceChecks = @(
        @{ Path = 'Rust/crates/rureal-codegen/src/render/stats.rs'; Needles = @(
            'RUREAL_ABI_FINGERPRINT', 'RUREAL_TARGET_TYPE', 'RUREAL_CODEGEN_VERSION', 'RUREAL_SCHEMA_VERSION',
            'RUREAL_IR_VERSION', 'RUREAL_HOST_ABI_VERSION', 'RUREAL_DESCRIPTOR_ABI_VERSION',
            'rureal_generated_abi_fingerprint') },
        @{ Path = 'Rust/crates/rureal-codegen/src/render/module.rs'; Needles = @(
            'RUREAL_ABI_FINGERPRINT', 'RUREAL_TARGET_TYPE', 'RUREAL_CODEGEN_VERSION', 'RUREAL_SCHEMA_VERSION',
            'RUREAL_IR_VERSION', 'RUREAL_HOST_ABI_VERSION', 'RUREAL_DESCRIPTOR_ABI_VERSION',
            'rureal_generated_abi_fingerprint') },
        @{ Path = 'Rust/crates/rureal-ir/src/module_manifest.rs'; Needles = @(
            'parse_module_manifest', 'duplicate_module_declaration', 'duplicate_package_owner') },
        @{ Path = 'Rust/crates/rureal-ir/src/lib.rs'; Needles = @('MODULE_MANIFEST_FILE') },
        @{ Path = 'Rust/crates/rureal-codegen/src/render_cpp.rs'; Needles = @(
            'RurealGeneratedGlue.inl', 'RurealGeneratedAbiFingerprint',
            'RurealGeneratedModuleAbiFingerprint', 'RUREAL_EXPECTED_ABI_FINGERPRINT',
            'RUREAL_EXPECTED_HOST_ABI_VERSION', 'RUREAL_EXPECTED_CLASS_ABI_VERSION',
            'RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION', 'write_outputs', 'generated_root') },
        @{ Path = 'Rust/crates/rureal-codegen/src/fingerprint.rs'; Needles = @(
            'snapshot_abi_fingerprint', 'artifact_abi_fingerprint',
            'HOST_ABI_VERSION', 'DESCRIPTOR_ABI_VERSION') },
        @{ Path = 'Source/Rureal/Private/RsGeneratedGlue.cpp'; Needles = @(
            'RurealGeneratedGlue.inl', 'HasGeneratedGlue', 'GetGeneratedAbiFingerprint',
            'RurealGeneratedAbiFingerprint') },
        @{ Path = 'Source/Rureal/Public/Interop/RsGeneratedGlue.h'; Needles = @(
            'HasGeneratedGlue', 'GetGeneratedAbiFingerprint') },
        @{ Path = 'Source/Rureal/Private/Runtime/RsModuleFingerprint.cpp'; Needles = @(
            'rureal_generated_abi_fingerprint', 'GetGeneratedAbiFingerprint',
            'HostGlueUnavailable', 'MissingModuleExport', 'Mismatch') },
        @{ Path = 'Source/Rureal/Private/Runtime/RsModuleFingerprint.h'; Needles = @(
            'VerifyLoadedModuleGeneratedAbiFingerprint', 'IsAccepted', 'HostGlueUnavailable') },
        @{ Path = 'Source/Rureal/Private/Runtime/RsRuntimeHost.cpp'; Needles = @(
            'VerifyLoadedModuleGeneratedAbiFingerprint', 'FingerprintVerification.IsAccepted') },
        @{ Path = 'Source/Rureal/Public/Interop/RsValueCodec.h'; Needles = @(
            'FRsValueCodec', 'FRsValueCodecArena') },
        @{ Path = 'Rust/crates/rureal-sys/capabilities.inl'; Needles = @(
            'TypedHandles', 'DataCodecV2', 'ReflectionEpoch', 'GeneratedAbiFingerprint') },
        @{ Path = 'Source/Rureal/Rureal.Build.cs'; Needles = @(
            'Intermediate', 'Rureal', 'Generated', 'RurealGeneratedGlue.inl', 'PrivateIncludePaths',
            'Directory.CreateDirectory', '.rureal-generated') },
        @{ Path = 'Source/RurealTests/Public/RsTestFixture.h'; Needles = @(
            'FRsTestFixture', 'ERsTestProbe', 'ResolveTestFixtures', 'RequireTestFixtures') },
        @{ Path = 'Source/RurealTests/Private/RsTestFixture.cpp'; Needles = @(
            'rureal_test_fixtures', 'ATestRustActor', 'ERsTestProbe::ReceiveTick') },
        @{ Path = 'Rureal.uplugin'; Needles = @('"Name": "RurealTests"', '"Type": "Editor"') },
        @{ Path = 'Source/RurealTests/RurealTests.Build.cs'; Needles = @('RurealTests', 'RurealEditor', 'Rureal') },
        @{ Path = 'Rust/crates/rureal-codegen/src/workspace.rs'; Needles = @(
            'RurealBindings.json', 'rootAliases', 'explicit dependency migration',
            'WorkspaceExtension', 'facade_reexport', 'generate_workspace', 'generated_cpp_glue',
            'write_outputs', 'test_only', 'crate_root', 'validate_owned_enum_contracts',
            'handwritten_enum_conversion_missing') },
        @{ Path = 'Rust/crates/rureal-codegen/src/render/workspace.rs'; Needles = @(
            'bindings/src/lib.rs', 'bindings/src/abi.rs', 'RUREAL_ABI_FINGERPRINT',
            'RootAliasPlan', 'plan_root_aliases', 'facade_reexport', 'pub use',
            'assert_layouts', 'warm_up', 'cfg(test)', 'test_only', 'crate_root') },
        @{ Path = 'Rust/xtask/src/generate.rs'; Needles = @(
            '--workspace', 'sdk_workspace_extensions', 'fastpath', 'math.rs',
            'hit_result.rs', 'input.rs', 'transform.rs', 'test_support.rs', 'test_only',
            'crate_root', 'generate_workspace', 'removed in P6') },
        @{ Path = 'Rust/xtask/src/migrate.rs'; Needles = @(
            'RurealBindings.json', 'rureal-engine', '--diff',
            'pub use aliases cannot fix Cargo paths') },
        @{ Path = 'Build/Scripts/Test-RurealAutomation.ps1'; Needles = @(
            'rureal_test_fixtures', 'rureal_benchmark', 'Remove-StagedFixture', '--versioned',
            'RurealBindings.json', '--bindings-workspace', '--expected-abi-fingerprint',
            'abiFingerprint', 'Assert-BindingsWorkspacePrepared', 'bindings/src/abi.rs') },
        @{ Path = 'Tests/Fixtures/Rust/rureal_test_fixtures/src/lib.rs'; Needles = @(
            'ATestRustActor', 'ITestRustProbe', 'FTestRustPoint', 'FTestRustPointAlt',
            'ATestRustNativeEventProbe', 'ATestRustComponentOverride', 'UEnumPropertyFixture') }
    )
    $retiredFiles = @(
        'Rust/crates/rureal-ir/src/legacy.rs',
        'Rust/crates/rureal-core/src/script/array.rs',
        'Rust/crates/rureal-core/keyed_bindings_rsscript_containers.inl',
        'Rust/crates/rureal-core/keyed_bindings_rsscript_delegates.inl',
        'Rust/crates/rureal-core/keyed_bindings_rsscript_structs.inl',
        'Rust/crates/rureal-core/reflection_bindings_structs.inl',
        'Source/Rureal/Private/Binds/Bind_RsScript_Structs.cpp',
        'Source/Rureal/Private/Runtime/RsScriptSmoke.cpp',
        'Source/Rureal/Public/Types/RsTestFixture.h',
        'Source/RurealEditor/Private/Diagnostics/RsAsyncCancellationProbe.h',
        'Source/Rureal/Private/Extensions/Replication/RsReplicationTestObject.h',
        'Source/Rureal/Private/Extensions/Replication/RsReplicationTestObject.cpp',
        'Source/Rureal/Private/Extensions/Replication/RsReplicationNetworkFixture.cpp',
        'Source/RurealEditor/Private/Diagnostics/RsScsFixture.h',
        'Rust/crates/rureal-codegen/src/generator.rs',
        'Rust/crates/rureal-codegen/src/render/summary.rs',
        'Rust/crates/rureal-engine/build.rs',
        'Rust/crates/rureal-engine/Cargo.toml',
        'Rust/crates/rureal-engine/src/lib.rs',
        'Rust/target/rureal/generated.rs'
    )
    $forbiddenChecks = @(
        @{ Path = 'Rust/crates/rureal-ir/src/lib.rs'; Forbidden = @('pub mod legacy') },
        @{ Path = 'Rust/crates/rureal-ir/src/model.rs'; Forbidden = @('LegacySchema') },
        @{ Path = 'Rust/crates/rureal-codegen/src/lib.rs'; Forbidden = @(
            'pub use generator', 'model::GenerateReport') },
        @{ Path = 'Rust/crates/rureal-codegen/src/workspace.rs'; Forbidden = @(
            'root-write', 'aliases.exported') },
        @{ Path = 'Rust/crates/rureal-codegen/src/render/workspace.rs'; Forbidden = @(
            '过渡期根级别名', 'aliases.exported') },
        @{ Path = 'Rust/xtask/src/generate.rs'; Forbidden = @(
            'legacy_mode', 'rureal_codegen::generate(') },
        @{ Path = 'Rust/crates/rureal-core/src/script.rs'; Forbidden = @('pub mod array') },
        @{ Path = 'Rust/crates/rureal-core/src/script/access.rs'; Forbidden = @('mod legacy', '#[deprecated') },
        @{ Path = 'Rust/crates/rureal-core/src/script/convert.rs'; Forbidden = @('mod legacy', '#[deprecated') },
        @{ Path = 'Rust/crates/rureal-core/src/binding/engine.rs'; Forbidden = @('pub fn raw(self)') },
        @{ Path = 'Source/Rureal/Private/Rureal.cpp'; Forbidden = @(
            'RunScriptActorSmokeTest', 'RunScriptTypeSmokeTest', 'ConsoleSpawnScriptActor', 'ConsoleTestScriptTypes') },
        @{ Path = 'Source/Rureal/Public/Runtime/RsRuntimeHost.h'; Forbidden = @(
            'RunScriptActorSmokeTest', 'RunScriptTypeSmokeTest') },
        @{ Path = 'Source/Rureal/Public/Rureal.h'; Forbidden = @(
            'ConsoleSpawnScriptActor', 'ConsoleTestScriptTypes') },
        @{ Path = 'Source/RurealEditor/Private/Diagnostics/RsBenchmark.cpp'; Forbidden = @('ATestRustActor') },
        @{ Path = 'Tests/Fixtures/Rust/rureal_test_fixtures/src/lib.rs'; Forbidden = @('ARurealBenchmarkActor') },
        @{ Path = 'Rureal.uplugin'; Forbidden = @('rureal_test_fixtures', 'rureal_benchmark', 'Tests/Fixtures') },
        @{ Path = 'Build/Scripts/Test-RurealAutomation.ps1'; Forbidden = @('Saved/BenchmarkFixture', 'Saved\\BenchmarkFixture') },
        @{ Path = 'Tests/Fixtures/Rust/rureal_test_fixtures/Cargo.toml'; Forbidden = @('Saved/BenchmarkFixture', 'Saved\\BenchmarkFixture', 'rureal-engine') },
        @{ Path = 'Tests/Fixtures/Rust/rureal_benchmark/Cargo.toml'; Forbidden = @('Saved/BenchmarkFixture', 'Saved\\BenchmarkFixture', 'rureal-engine') },
        @{ Path = 'Tests/Fixtures/Rust/rureal_test_fixtures/src/lib.rs'; Forbidden = @('Saved/BenchmarkFixture', 'Saved\\BenchmarkFixture') },
        @{ Path = 'Tests/Fixtures/Rust/rureal_benchmark/lib.rs'; Forbidden = @('Saved/BenchmarkFixture', 'Saved\\BenchmarkFixture') }
    )
    $problems = [System.Collections.Generic.List[string]]::new()
    $fixtureNamePattern = 'ATestRustActor|rureal_template|rureal_test_fixtures|ITestRustProbe|FTestRustPointAlt|FTestRustPoint|FTestRustWide|ATestRustNativeEventProbe|ATestRustComponentOverride|UEnumPropertyFixture|ETestRustColor|ETestRustPath|ProbeGenerated[A-Za-z]+|ProbeStringMapWriteback|ProbeStringSetWriteback|ProbeUnsignedMapWriteback|ProbeEnumMapKey|ProbeEnumMapValue|ProbeEnumSetElement|ProbeMapPropertyWriteback|ProbeSetPropertyWriteback|ProbeStructPropertyWriteback|ProbeMapReturnStaging|ProbeArrayReturnStaging|ProbeArrayWriteback|ProbeContainerOutputStaging|ProbeContainerReferenceRead|ProbeTextRoundtrip|ProbeOptionalTextAndArray|ProbeWideSetReturn'
    foreach ($directory in 'Source/Rureal', 'Source/RurealBinds', 'Source/RurealUtilities', 'Source/RurealEditor') {
        $searchRoot = [System.IO.Path]::Combine($Root, $directory.Replace('/', [System.IO.Path]::DirectorySeparatorChar))
        if (-not (Test-Path -LiteralPath $searchRoot -PathType Container)) { continue }
        foreach ($source in Get-ChildItem -LiteralPath $searchRoot -Recurse -File -Include '*.cpp', '*.h') {
            $relative = [System.IO.Path]::GetRelativePath($Root, $source.FullName) -replace '\\', '/'
            $text = [System.IO.File]::ReadAllText($source.FullName)
            if ($text -match $fixtureNamePattern) {
                $problems.Add("$relative contains a concrete fixture name or probe function")
            }
        }
    }
    $workspaceText = Read-RequiredText $Root 'Rust/Cargo.toml'
    if ($workspaceText -match 'Tests/Fixtures|rureal_test_fixtures|rureal_benchmark') {
        $problems.Add('Rust/Cargo.toml must not include test fixture crates in the release workspace')
    }
    foreach ($fixtureManifest in 'Tests/Fixtures/Rust/rureal_test_fixtures/Cargo.toml',
        'Tests/Fixtures/Rust/rureal_benchmark/Cargo.toml') {
        $manifestText = Read-RequiredText $Root $fixtureManifest
        if ($manifestText -notmatch '(?m)^\s*\[workspace\]\s*$') {
            $problems.Add("$fixtureManifest must declare a standalone [workspace] so release staging cannot include it")
        }
    }
    $savedPattern = 'Saved[/\\]'
    foreach ($fixturePath in 'Tests/Fixtures/Rust/rureal_test_fixtures/src/lib.rs',
        'Tests/Fixtures/Rust/rureal_benchmark/lib.rs') {
        $fixtureText = Read-RequiredText $Root $fixturePath
        if ($fixtureText -match $savedPattern) {
            $problems.Add("$fixturePath uses Saved/ as a fixture or prerequisite path")
        }
    }
    foreach ($relative in $retiredFiles) {
        if (Test-Path -LiteralPath ([System.IO.Path]::Combine($Root, $relative)) -PathType Leaf) {
            $problems.Add("$relative must be removed after its transition evidence landed")
        }
    }
    foreach ($check in $sourceChecks) {
        $text = Read-RequiredText $Root $check.Path
        foreach ($needle in $check.Needles) {
            if (-not $text.Contains($needle, [System.StringComparison]::Ordinal)) {
                $problems.Add("$($check.Path) is missing expected contract text '$needle'")
            }
        }
    }
    foreach ($check in $forbiddenChecks) {
        $text = Read-RequiredText $Root $check.Path
        foreach ($needle in $check.Forbidden) {
            if ($text.Contains($needle, [System.StringComparison]::Ordinal)) {
                $problems.Add("$($check.Path) still contains retired contract text '$needle'")
            }
        }
    }
    # Retired path-hot-path: macro production sources must not construct a
    # standalone named Path::new(...). The token must not be preceded by an
    # identifier character, so FFieldPath::new / FSoftObjectPath::new are fine.
    $pathHotPathSources = @(
        'Rust/crates/rureal-macros/src/property.rs',
        'Rust/crates/rureal-macros/src/macros/ty.rs',
        'Rust/crates/rureal-macros/src/macros/uclass.rs'
    )
    $pathConstructorPattern = '(?<![A-Za-z0-9_])Path\s*::\s*new\s*\('
    foreach ($relative in $pathHotPathSources) {
        $text = Read-RequiredText $Root $relative
        $production = ($text -split '#\[cfg\(test\)\]', 2)[0]
        if ([System.Text.RegularExpressions.Regex]::IsMatch($production, $pathConstructorPattern)) {
            $problems.Add(
                "$relative constructs a named Path::new on the production hot path; " +
                'use PropertyHandle/PropertyPathHandle and try_* paths')
        }
    }
    $docNeedles = @(
        'Intermediate/Rureal/Generated/<Target>/<Module>/RurealGeneratedGlue.inl',
        'RurealGeneratedAbiFingerprint',
        'RUREAL_ABI_FINGERPRINT',
        'RsGeneratedGlue.cpp',
        'RsGeneratedGlue.h',
        'rureal_generated_abi_fingerprint'
    )
    foreach ($doc in 'README.md', 'README.zh-CN.md') {
        $text = Read-RequiredText $Root $doc
        foreach ($needle in $docNeedles) {
            if (-not $text.Contains($needle, [System.StringComparison]::Ordinal)) {
                $problems.Add("$doc is missing generated-glue/fingerprint contract text '$needle'")
            }
        }
        foreach ($needle in 'RurealBindings.json', 'bindings/src/abi.rs',
            'ue = { package = "rureal-bindings"', '#[entry(bindings = ue)]', 'ue::fastpath',
            'rootAliases') {
            if (-not $text.Contains($needle, [System.StringComparison]::Ordinal)) {
                $problems.Add("$doc is missing workspace manifest/migration contract text '$needle'")
            }
        }
    }
    $abiDoc = Read-RequiredText $Root 'Docs/Abi-Contract.zh-CN.md'
    foreach ($needle in 'RurealBindings.json', 'bindings/src/abi.rs', 'rootAliases',
        'snapshotHash', 'abiFingerprint', 'ue = { package = "rureal-bindings"',
        '#[entry(bindings = ue)]', 'ue::fastpath') {
        if (-not $abiDoc.Contains($needle, [System.StringComparison]::Ordinal)) {
            $problems.Add("Docs/Abi-Contract.zh-CN.md is missing workspace manifest/migration contract text '$needle'")
        }
    }
    foreach ($doc in 'Templates/Blank/README.md', 'Templates/RustOnly/README.md') {
        $text = Read-RequiredText $Root $doc
        if (-not $text.Contains('ue = { package = "rureal-bindings"', [System.StringComparison]::Ordinal)) {
            $problems.Add("$doc is missing the workspace dependency path note")
        }
    }
    if ($problems.Count -gt 0) {
        Fail ("Generated glue/fingerprint contract drift:`n  " + ($problems -join "`n  "))
    }
}

function Get-GitHubAnchor {
    param([Parameter(Mandatory)][string]$Heading)
    $text = [System.Text.RegularExpressions.Regex]::Replace($Heading.Trim(), '<[^>]*>', '')
    $text = $text.Replace('`', '').ToLowerInvariant()
    $builder = [System.Text.StringBuilder]::new()
    foreach ($character in $text.ToCharArray()) {
        if ([char]::IsLetterOrDigit($character) -or $character -eq '_' -or $character -eq '-') {
            [void]$builder.Append($character)
        }
        elseif ($character -eq ' ') {
            [void]$builder.Append('-')
        }
    }
    return $builder.ToString()
}

function Get-MarkdownHeadings {
    param([Parameter(Mandatory)][string]$Path)
    $headings = [System.Collections.Generic.List[string]]::new()
    $inFence = $false
    foreach ($line in [System.IO.File]::ReadAllLines($Path)) {
        $trimmed = $line.TrimStart()
        if ($trimmed.StartsWith('```') -or $trimmed.StartsWith('~~~')) {
            $inFence = -not $inFence
            continue
        }
        if ($inFence) { continue }
        if ($line -match '^(#{1,6})[ \t]+(.+?)[ \t]*#*[ \t]*$') {
            $headings.Add($Matches[2].Trim())
        }
    }
    return ,$headings
}

function Assert-MarkdownLinks {
    param([Parameter(Mandatory)][string]$Root)
    $problems = [System.Collections.Generic.List[string]]::new()
    $markdownFiles = [System.Collections.Generic.List[System.IO.FileInfo]]::new()
    foreach ($file in @(Get-ChildItem -LiteralPath $Root -File -Filter '*.md')) {
        $markdownFiles.Add($file)
    }
    foreach ($subtree in 'Docs', 'Templates', 'Build/Scripts', 'Rust/xtask') {
        $directory = [System.IO.Path]::Combine($Root, $subtree)
        if (Test-Path -LiteralPath $directory -PathType Container) {
            foreach ($file in @(Get-ChildItem -LiteralPath $directory -Recurse -File -Filter '*.md')) {
                $markdownFiles.Add($file)
            }
        }
    }
    $skipSegments = @('.git', 'Intermediate', 'Binaries', 'target', 'obj')
    foreach ($file in $markdownFiles) {
        $relative = [System.IO.Path]::GetRelativePath($Root, $file.FullName) -replace '\\', '/'
        $segments = $relative -split '/'
        $skip = $false
        foreach ($segment in $segments) {
            if ($skipSegments -contains $segment) { $skip = $true; break }
        }
        if ($skip -or $relative.StartsWith('Build/Scripts/bin/', [System.StringComparison]::OrdinalIgnoreCase)) {
            continue
        }

        $inFence = $false
        $lineNumber = 0
        foreach ($rawLine in [System.IO.File]::ReadAllLines($file.FullName)) {
            $lineNumber++
            $trimmed = $rawLine.TrimStart()
            if ($trimmed.StartsWith('```') -or $trimmed.StartsWith('~~~')) {
                $inFence = -not $inFence
                continue
            }
            if ($inFence) { continue }
            $scan = [System.Text.RegularExpressions.Regex]::Replace($rawLine, '`[^`]*`', '')
            $matches = [System.Text.RegularExpressions.Regex]::Matches($scan, '!?\[[^\]]*\]\(([^)]+)\)')
            foreach ($match in $matches) {
                $rawTarget = $match.Groups[1].Value.Trim()
                if ($rawTarget.StartsWith('<')) {
                    $end = $rawTarget.IndexOf('>')
                    if ($end -lt 1) {
                        $problems.Add("$relative`:$lineNumber has an unterminated <...> link target")
                        continue
                    }
                    $rawTarget = $rawTarget.Substring(1, $end - 1)
                }
                else {
                    $rawTarget = ($rawTarget -split '\s+', 2)[0]
                }
                if ($rawTarget -match '^(?i)(https?:|mailto:|data:|tel:)' -or $rawTarget.StartsWith('//')) {
                    continue
                }
                $targetPath = $rawTarget
                $anchor = ''
                $hashIndex = $targetPath.IndexOf('#')
                if ($hashIndex -ge 0) {
                    $anchor = $targetPath.Substring($hashIndex + 1)
                    $targetPath = $targetPath.Substring(0, $hashIndex)
                }
                try {
                    $targetPath = [System.Uri]::UnescapeDataString($targetPath)
                    if ($anchor.Length -gt 0) {
                        $anchor = [System.Uri]::UnescapeDataString($anchor)
                    }
                }
                catch { }

                if ([string]::IsNullOrEmpty($targetPath)) {
                    $resolved = $file.FullName
                    $shownTarget = $relative
                }
                else {
                    if ($targetPath.StartsWith('/')) {
                        $candidate = [System.IO.Path]::Combine($Root, $targetPath.TrimStart('/'))
                    }
                    else {
                        $candidate = [System.IO.Path]::Combine($file.DirectoryName, $targetPath)
                    }
                    $resolved = [System.IO.Path]::GetFullPath($candidate)
                    $shownTarget = $targetPath
                }
                if (-not (Test-Path -LiteralPath $resolved -PathType Leaf)) {
                    $problems.Add("$relative`:$lineNumber -> '$rawTarget' (missing file '$shownTarget')")
                    continue
                }
                if ($anchor.Length -gt 0 -and
                    [System.IO.Path]::GetExtension($resolved) -in '.md', '.markdown') {
                    $foundHeading = $false
                    foreach ($heading in (Get-MarkdownHeadings $resolved)) {
                        if ([string]::Equals($heading, $anchor, [System.StringComparison]::OrdinalIgnoreCase) -or
                            [string]::Equals((Get-GitHubAnchor $heading), $anchor,
                                [System.StringComparison]::OrdinalIgnoreCase)) {
                            $foundHeading = $true
                            break
                        }
                    }
                    if (-not $foundHeading) {
                        $problems.Add("$relative`:$lineNumber -> '$rawTarget' (missing heading '#$anchor' in '$shownTarget')")
                    }
                }
            }
            $htmlMatches = [System.Text.RegularExpressions.Regex]::Matches(
                $scan, '(?i)\b(?:href|src)\s*=\s*"([^"]+)"')
            foreach ($match in $htmlMatches) {
                $target = $match.Groups[1].Value.Trim()
                if ($target -match '^(?i)(https?:|mailto:|data:|tel:)' -or $target.StartsWith('//') -or
                    $target.StartsWith('#')) {
                    continue
                }
                try { $target = [System.Uri]::UnescapeDataString($target) } catch { }
                $candidate = if ($target.StartsWith('/')) {
                    [System.IO.Path]::Combine($Root, $target.TrimStart('/'))
                }
                else {
                    [System.IO.Path]::Combine($file.DirectoryName, $target)
                }
                $resolved = [System.IO.Path]::GetFullPath($candidate)
                if (-not (Test-Path -LiteralPath $resolved -PathType Leaf)) {
                    $problems.Add("$relative`:$lineNumber -> HTML target '$target' (missing file)")
                }
            }
        }
    }
    if ($problems.Count -gt 0) {
        Fail ("Broken local Markdown links:`n  " + ($problems -join "`n  "))
    }
}

try {
    $pluginRoot = Resolve-PluginRoot
    $projectRoot = [System.IO.Path]::GetFullPath(
        [System.IO.Path]::Combine($pluginRoot, '..', '..'))

    # 1) Declared exporter constants and the Rust single source.
    $specsText = Read-RequiredText $pluginRoot 'Source/RurealGlue/Exporter/ReflectionSpecs.cs'
    $declaredSchema = [int](Read-RequiredMatch $specsText '\bconst\s+int\s+SchemaVersion\s*=\s*(\d+)\s*;' 'ReflectionSpecs.SchemaVersion')
    $declaredIr = [int](Read-RequiredMatch $specsText '\bconst\s+int\s+IrVersion\s*=\s*(\d+)\s*;' 'ReflectionSpecs.IrVersion')
    $exporterVersion = Read-RequiredMatch $specsText '\bconst\s+string\s+ExporterVersion\s*=\s*"([^"]+)"\s*;' 'ReflectionSpecs.ExporterVersion'
    $declaredDepth = [int](Read-RequiredMatch $specsText '\bconst\s+int\s+MaxContainerDepth\s*=\s*(\d+)\s*;' 'ReflectionSpecs.MaxContainerDepth')
    $schemaIdentityFile = Read-RequiredMatch $specsText '\bconst\s+string\s+SchemaIdentityFile\s*=\s*"([^"]+)"\s*;' 'ReflectionSpecs.SchemaIdentityFile'

    # ABI constants: shared schema/header sources must agree across Rust and C++.
    $hostAbiText = Read-RequiredText $pluginRoot 'Rust/crates/rureal-sys/host_abi.inl'
    $hostAbi = [int](Read-RequiredMatch $hostAbiText '(?m)^[ \t]*RUREAL_HOST_VERSION\([ \t]*(\d+)[ \t]*,' 'host_abi.inl RUREAL_HOST_VERSION')
    $scriptRsText = Read-RequiredText $pluginRoot 'Rust/crates/rureal-sys/src/script.rs'
    $classAbi = [int](Read-RequiredMatch $scriptRsText '(?m)^[ \t]*pub[ \t]+const[ \t]+SCRIPT_ABI_VERSION[ \t]*:[ \t]*i32[ \t]*=[ \t]*(\d+)[ \t]*;' 'rureal-sys SCRIPT_ABI_VERSION')
    $descriptorRsText = Read-RequiredText $pluginRoot 'Rust/crates/rureal-sys/src/descriptor.rs'
    $typeAbi = [int](Read-RequiredMatch $descriptorRsText '(?m)^[ \t]*pub[ \t]+const[ \t]+SCRIPT_TYPE_ABI_VERSION[ \t]*:[ \t]*i32[ \t]*=[ \t]*(\d+)[ \t]*;' 'rureal-sys SCRIPT_TYPE_ABI_VERSION')
    $interopText = Read-RequiredText $pluginRoot 'Source/Rureal/Public/Interop/RsInterop.h'
    $cppClassAbi = [int](Read-RequiredMatch $interopText 'constexpr[ \t]+int32[ \t]+ScriptAbiVersion[ \t]*=[ \t]*(\d+)[ \t]*;' 'RsInterop.h ScriptAbiVersion')
    $cppTypeAbi = [int](Read-RequiredMatch $interopText 'constexpr[ \t]+int32[ \t]+ScriptTypeAbiVersion[ \t]*=[ \t]*(\d+)[ \t]*;' 'RsInterop.h ScriptTypeAbiVersion')
    if ($cppClassAbi -ne $classAbi) {
        Fail "RsInterop.h ScriptAbiVersion $cppClassAbi does not match rureal-sys SCRIPT_ABI_VERSION $classAbi."
    }
    if ($cppTypeAbi -ne $typeAbi) {
        Fail "RsInterop.h ScriptTypeAbiVersion $cppTypeAbi does not match rureal-sys SCRIPT_TYPE_ABI_VERSION $typeAbi."
    }

    if ($declaredSchema -le 0) { Fail "ReflectionSpecs.SchemaVersion must be positive (found $declaredSchema)." }
    if ($declaredIr -le 0) { Fail "ReflectionSpecs.IrVersion must be positive (found $declaredIr)." }
    if ($declaredDepth -le 0) { Fail "ReflectionSpecs.MaxContainerDepth must be positive (found $declaredDepth)." }
    if ([string]::IsNullOrWhiteSpace($exporterVersion)) {
        Fail 'ReflectionSpecs.ExporterVersion must not be empty.'
    }
    if ($schemaIdentityFile -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]*\.json$') {
        Fail "ReflectionSpecs.SchemaIdentityFile '$schemaIdentityFile' must be a plain JSON file name."
    }

    $irLibText = Read-RequiredText $pluginRoot 'Rust/crates/rureal-ir/src/lib.rs'
    $rustSchema = [int](Read-RequiredMatch $irLibText 'pub\s+const\s+SCHEMA_VERSION\s*:\s*u64\s*=\s*(\d+)\s*;' 'rureal-ir SCHEMA_VERSION')
    $rustIr = [int](Read-RequiredMatch $irLibText 'pub\s+const\s+IR_VERSION\s*:\s*u64\s*=\s*(\d+)\s*;' 'rureal-ir IR_VERSION')
    if ($rustSchema -ne $declaredSchema) {
        Fail "rureal-ir SCHEMA_VERSION $rustSchema does not match ReflectionSpecs.SchemaVersion $declaredSchema."
    }
    if ($rustIr -ne $declaredIr) {
        Fail "rureal-ir IR_VERSION $rustIr does not match ReflectionSpecs.IrVersion $declaredIr."
    }

    # 2) Codegen re-exports the single source instead of redefining it.
    $codegenLibText = Read-RequiredText $pluginRoot 'Rust/crates/rureal-codegen/src/lib.rs'
    if ($codegenLibText -match '\bconst\s+(SCHEMA_VERSION|IR_VERSION)\b') {
        Fail 'rureal-codegen must not redefine SCHEMA_VERSION or IR_VERSION.'
    }
    $reExports = [System.Text.RegularExpressions.Regex]::Matches(
        $codegenLibText, 'pub\s+use\s+rureal_ir::([^;]+);')
    $reExportText = (@($reExports | ForEach-Object { $_.Groups[1].Value }) -join ' ')
    foreach ($constant in 'SCHEMA_VERSION', 'IR_VERSION') {
        if ($reExportText -notmatch ("\b" + $constant + "\b")) {
            Fail "rureal-codegen must re-export $constant from rureal_ir."
        }
    }

    # 3) Shared type rules and capability manifest wiring.
    $scriptTypesText = Read-RequiredText $pluginRoot 'Rust/crates/rureal-sys/script_types.inl'
    $scriptTypes = Read-ScriptTypes $scriptTypesText
    $scriptKinds = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    foreach ($row in $scriptTypes) {
        [void]$scriptKinds.Add($row.Kind)
    }

    $capabilitiesText = Read-RequiredText $pluginRoot 'Rust/crates/rureal-sys/type_capabilities.inl'
    $capabilityManifest = Read-TypeCapabilities $capabilitiesText $scriptKinds

    $csprojRelative = 'Source/RurealGlue/RurealGlue.ubtplugin.csproj'
    $csprojPath = [System.IO.Path]::Combine($pluginRoot, $csprojRelative)
    $csprojText = Read-RequiredText $pluginRoot $csprojRelative
    $embeddedResources = Read-EmbeddedResources $csprojPath $csprojText

    $scriptTypesPath = [System.IO.Path]::GetFullPath(
        [System.IO.Path]::Combine($pluginRoot, 'Rust/crates/rureal-sys/script_types.inl'))
    $capabilitiesPath = [System.IO.Path]::GetFullPath(
        [System.IO.Path]::Combine($pluginRoot, 'Rust/crates/rureal-sys/type_capabilities.inl'))
    if (-not $embeddedResources.ContainsKey($scriptTypesPath)) {
        Fail 'RurealGlue.ubtplugin.csproj does not embed Rust/crates/rureal-sys/script_types.inl.'
    }
    if (-not $embeddedResources.ContainsKey($capabilitiesPath)) {
        Fail 'RurealGlue.ubtplugin.csproj does not embed Rust/crates/rureal-sys/type_capabilities.inl.'
    }
    $scriptTypeLogicalName = $embeddedResources[$scriptTypesPath]
    $capabilitiesLogicalName = $embeddedResources[$capabilitiesPath]

    $typeMappingText = Read-RequiredText $pluginRoot 'Source/RurealGlue/Exporter/TypeMapping.cs'
    $resourceNames = @([System.Text.RegularExpressions.Regex]::Matches(
            $typeMappingText, '\bconst\s+string\s+Resource\s*=\s*"([^"]+)"') |
        ForEach-Object { $_.Groups[1].Value })
    foreach ($logicalName in $scriptTypeLogicalName, $capabilitiesLogicalName) {
        if ($resourceNames -notcontains $logicalName) {
            Fail "Embedded resource LogicalName '$logicalName' is not referenced by TypeMapping.cs."
        }
    }

    # 4) Cargo workspace and generator dependency wiring.
    $cargoTomlText = Read-RequiredText $pluginRoot 'Rust/Cargo.toml'
    $membersMatch = [System.Text.RegularExpressions.Regex]::Match(
        $cargoTomlText, '(?s)\bmembers\s*=\s*\[(.*?)\]')
    if (-not $membersMatch.Success) {
        Fail 'Rust/Cargo.toml has no workspace members list.'
    }
    $members = @([System.Text.RegularExpressions.Regex]::Matches(
            $membersMatch.Groups[1].Value, '"([^"]+)"') |
        ForEach-Object { $_.Groups[1].Value })
    if ($members -notcontains 'crates/rureal-ir') {
        Fail 'Rust/Cargo.toml workspace members do not include crates/rureal-ir.'
    }

    $codegenCargoText = Read-RequiredText $pluginRoot 'Rust/crates/rureal-codegen/Cargo.toml'
    $dependenciesMatch = [System.Text.RegularExpressions.Regex]::Match(
        $codegenCargoText, '(?ms)^\s*\[dependencies\]\s*(.*?)(?=^\s*\[|\z)')
    if (-not $dependenciesMatch.Success) {
        Fail 'Rust/crates/rureal-codegen/Cargo.toml has no [dependencies] section.'
    }
    $rurealIrDependency = [System.Text.RegularExpressions.Regex]::Match(
        $dependenciesMatch.Groups[1].Value, '(?m)^\s*rureal-ir\s*=\s*(.+)$')
    if (-not $rurealIrDependency.Success) {
        Fail 'rureal-codegen/Cargo.toml does not depend on rureal-ir.'
    }
    $pathMatch = [System.Text.RegularExpressions.Regex]::Match(
        $rurealIrDependency.Groups[1].Value, 'path\s*=\s*"([^"]+)"')
    if ($pathMatch.Success) {
        $dependencyPath = [System.IO.Path]::GetFullPath(
            [System.IO.Path]::Combine($pluginRoot, 'Rust/crates/rureal-codegen', $pathMatch.Groups[1].Value))
        $expectedPath = [System.IO.Path]::GetFullPath(
            [System.IO.Path]::Combine($pluginRoot, 'Rust/crates/rureal-ir'))
        if (-not [string]::Equals($dependencyPath, $expectedPath,
                [System.StringComparison]::OrdinalIgnoreCase)) {
            Fail "rureal-codegen rureal-ir path '$($pathMatch.Groups[1].Value)' does not resolve to Rust/crates/rureal-ir."
        }
    }

    # 5) Git index hygiene for generated artifacts and ignore rules.
    $trackedPaths = Get-TrackedPluginPaths $pluginRoot
    $trackedSet = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    foreach ($path in $trackedPaths) {
        [void]$trackedSet.Add($path)
    }

    $forbiddenPrefixes = @(
        'Intermediate/Rureal/',
        'Intermediate/Rureal/Bindings/',
        'Rust/target/',
        'Build/Scripts/bin/',
        'Build/Scripts/obj/',
        'Build/Scripts/Intermediate/',
        'Source/RurealGlue/bin/',
        'Source/RurealGlue/obj/'
    )
    $violations = [System.Collections.Generic.List[string]]::new()
    foreach ($path in $trackedPaths) {
        $violation = $false
        foreach ($prefix in $forbiddenPrefixes) {
            if ($path.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)) {
                $violation = $true
                break
            }
        }
        if (-not $violation -and $path -match '(?i)^Rust/(?:.*/)?target/') {
            $violation = $true
        }
        if (-not $violation) {
            $fileName = [System.IO.Path]::GetFileName($path)
            $inSourceTree = $path.StartsWith('Source/', [System.StringComparison]::OrdinalIgnoreCase) -or
                $path.StartsWith('Rust/', [System.StringComparison]::OrdinalIgnoreCase)
            $isGeneratedName = $fileName -ieq 'generated.rs' -or $fileName -ieq 'RurealGeneratedGlue.inl'
            if ($inSourceTree -and $isGeneratedName) {
                $violation = $true
            }
        }
        if ($violation) {
            $violations.Add($path)
        }
    }
    if ($violations.Count -gt 0) {
        Fail ("Generated artifacts are tracked in the Git index:`n  " + ($violations -join "`n  "))
    }

    Assert-GitIgnore $pluginRoot @(
        'Intermediate/Rureal/Reflection/RurealSchema.json',
        'Intermediate/Rureal/Generated/Target/Module/RurealGeneratedGlue.inl',
        'Intermediate/Rureal/Bindings/RurealBindings.json',
        'Intermediate/Rureal/Bindings/bindings/src/abi.rs',
        'Build/Scripts/bin/check.dll',
        'Build/Scripts/obj/check.json',
        'Build/Scripts/Intermediate/check',
        'Rust/target/check'
    )

    # 6) Optional local generated artifacts must agree with declarations.
    # Generated reflection and bindings live under the project root, not the plugin root.
    $reflectionDirectory = [System.IO.Path]::Combine(
        $projectRoot, 'Intermediate', 'Rureal', 'Reflection')
    if (Test-Path -LiteralPath $reflectionDirectory) {
        Assert-ReflectionIdentity $reflectionDirectory $schemaIdentityFile `
            $declaredSchema $declaredIr $exporterVersion
    }
    Assert-BindingsWorkspaceManifest $projectRoot
    Assert-GeneratedArtifacts @($pluginRoot, $projectRoot) $pluginRoot $trackedSet

    # 7) Documentation contracts, local links and generated-glue/fingerprint wiring.
    $contracts = [ordered]@{
        'host-abi' = $hostAbi
        'class-abi' = $classAbi
        'type-abi' = $typeAbi
        'reflection-schema' = $declaredSchema
        'reflection-ir' = $declaredIr
    }
    $requiredFiles = @(
        'README.md',
        'README.zh-CN.md',
        'Docs/Abi-Contract.zh-CN.md',
        'Docs/Interop-Alignment.zh-CN.md',
        'Templates/Blank/README.md',
        'Templates/RustOnly/README.md',
        'Build/Scripts/Win64ReleasePipelineEvidence.md',
        'Build/Scripts/Win64ReplicationFixture.zh-CN.md',
        'Build/Scripts/MeasureBenchmark.zh-CN.md',
        'Build/Scripts/RurealLegacyPerKindBaseline.txt',
        'Build/Scripts/Test-RurealReleaseContract.ps1',
        'Build/Scripts/Test-RurealReleaseReview.ps1'
    )
    Assert-RequiredFiles $pluginRoot $requiredFiles
    Assert-VersionTables $pluginRoot $contracts
    Assert-TransitionEntries $pluginRoot
    Assert-LegacyPerKindBaseline $pluginRoot
    Assert-GeneratedGlueContract $pluginRoot
    Assert-MarkdownLinks $pluginRoot

    Write-Output (
        "Release declarations: host ABI v$hostAbi, class ABI v$classAbi, type ABI v$typeAbi, " +
        "schema v$declaredSchema, IR v$declaredIr, " +
        "exporter $exporterVersion, max container depth $declaredDepth, " +
        "schema identity $schemaIdentityFile; script types $($scriptTypes.Count), " +
        "capability bits $($capabilityManifest.CapabilityCount), " +
        "capability kinds $($capabilityManifest.KindCount)")
    Write-Output (
        'Source/index precheck only: read-only check of source declarations and Git index; ' +
        'no build, deploy or release certification was performed.')
}
catch {
    [Console]::Error.WriteLine("Release contract check failed: $($_.Exception.Message)")
    exit 1
}
