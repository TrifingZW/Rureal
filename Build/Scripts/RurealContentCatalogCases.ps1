#Requires -Version 7.4
# Dot-sourced by Invoke-RurealContentCatalogFixture.ps1. This file never launches a process.

# Preserve order across the consumer, independent TSV checks and the cooked probe.
$CatalogPhases = [ordered] @{
    baseline = @('Keep', 'Old')
    add      = @('Keep', 'Old', 'Added')
    rename   = @('Keep', 'New', 'Added')
    delete   = @('Keep', 'Added')
}
$CatalogSymbols = @{
    tag     = 'TAG_RUREAL_CATALOG_CLASH_ID'
    channel = 'CHANNEL_RUREALCATALOGCLASH_ID'
    profile = 'PROFILE_RUREALCATALOGCLASH_ID'
}

function New-CatalogConfig([string] $Phase, [string] $Conflict, [string] $Directory) {
    # Never infer the exported channel/query indices from these config enum names.
    $Slots = @{ Keep = 1; Old = 3; New = 3; Added = 5 }
    $Engine = [Collections.Generic.List[string]]::new()
    $Tags = [Collections.Generic.List[string]]::new()
    $Engine.Add('[/Script/EngineSettings.GameMapsSettings]')
    $Engine.Add('GameDefaultMap=/Engine/Maps/Entry')
    $Engine.Add('EditorStartupMap=/Engine/Maps/Entry')
    $Engine.Add('[/Script/Engine.CollisionProfile]')
    $Tags.Add('[/Script/GameplayTags.GameplayTagsSettings]')
    $Tags.Add('ImportTagsFromConfig=True')
    $Channel = '+DefaultChannelResponses=(Channel=ECC_GameTraceChannel{0},DefaultResponse=ECR_Block,bTraceType={1},bStaticObject=False,Name="{2}")'
    $ProfileLine = '+Profiles=(Name="{0}",CollisionEnabled=QueryOnly,bCanModify=True,ObjectTypeName="{1}",CustomResponses=((Channel="{2}",Response=ECR_Overlap)))'
    $Tag = '+GameplayTagList=(Tag="Rureal.Catalog.{0}",DevComment="")'
    foreach ($Key in $CatalogPhases[$Phase]) {
        $Prefix = "RurealCatalog$Key"
        $Engine.Add(($Channel -f $Slots[$Key], 'False', "${Prefix}Object"))
        $Engine.Add(($Channel -f ($Slots[$Key] + 1), 'True', "${Prefix}Trace"))
        $Engine.Add(($ProfileLine -f "${Prefix}Profile", "${Prefix}Object", "${Prefix}Trace"))
        $Tags.Add(($Tag -f $Key))
    }
    # A valid change to the first member must not leak out if the second member fails.
    if ($Conflict -in 'channel', 'profile') { $Tags.Add(($Tag -f 'Uncommitted')) }
    # Distinct UE names (and distinct slots) that collide only after Rust normalization.
    $Index = 7
    foreach ($Suffix in 'Clash-Id', 'Clash_Id') {
        switch ($Conflict) {
            tag     { $Tags.Add(($Tag -f $Suffix)) }
            channel { $Engine.Add(($Channel -f $Index, 'True', "RurealCatalog$Suffix")) }
            profile { $Engine.Add(($ProfileLine -f "RurealCatalog$Suffix", 'RurealCatalogKeepObject', 'RurealCatalogKeepTrace')) }
        }
        $Index++
    }
    [IO.File]::WriteAllLines((Join-Path $Directory 'DefaultEngine.ini'), $Engine)
    [IO.File]::WriteAllLines((Join-Path $Directory 'DefaultGameplayTags.ini'), $Tags)
}

function Read-CatalogRows([string] $Directory, [string] $Name, [string] $Schema) {
    $Path = Join-Path $Directory "$Name.tsv"
    $Bytes = [IO.File]::ReadAllBytes($Path)
    $Text = [Text.UTF8Encoding]::new($false, $true).GetString($Bytes)
    if (!$Text.StartsWith("rureal-$Schema`t1`n", [StringComparison]::Ordinal) -or
        !$Text.EndsWith("`n", [StringComparison]::Ordinal) -or $Text.Contains("`r") -or $Text.Contains("`n`n")) {
        throw "Expected a complete UTF-8 LF snapshot without BOM: $Path"
    }
    $Text.TrimEnd("`n").Split("`n") | Select-Object -Skip 1
}

function Assert-CatalogConflict([string] $Directory, [string] $Conflict) {
    $Tags = @(Read-CatalogRows $Directory GameplayTags gameplay-tags)
    if ($Conflict -eq 'tag') {
        $Rows = $Tags
    } else {
        if ($Tags -cnotcontains "tag`tRureal.Catalog.Uncommitted") { throw 'Expected a real change to the first catalog.' }
        $Rows = @(Read-CatalogRows $Directory Collision collision)
    }
    foreach ($Suffix in 'Clash-Id', 'Clash_Id') {
        $Name = if ($Conflict -eq 'tag') { "Rureal.Catalog.$Suffix" } else { "RurealCatalog$Suffix" }
        $Pattern = '^' + [regex]::Escape("$Conflict`t$Name") + '(?:\t|$)'
        if (@($Rows -cmatch $Pattern).Count -ne 1) { throw "Missing or duplicate live conflict input: $Name" }
    }
}

function Get-CatalogLiveRows([string] $Directory, [string] $Phase) {
    $Tags = @(Read-CatalogRows $Directory GameplayTags gameplay-tags | Where-Object { $_ -match '^tag\tRureal\.Catalog(?:\.|$)' })
    $Collision = @(Read-CatalogRows $Directory Collision collision | Where-Object { $_ -match '^(?:channel|profile)\tRurealCatalog' })
    $Keys = $CatalogPhases[$Phase]
    if ($Tags.Count -ne 1 + $Keys.Count -or $Tags -cnotcontains "tag`tRureal.Catalog" -or $Collision.Count -ne 3 * $Keys.Count) {
        throw "Unexpected fixture rows or missing implicit parent in $Directory"
    }
    $Result = @{}
    foreach ($Key in $Keys) {
        $Prefix = "RurealCatalog$Key"
        if ($Tags -cnotcontains "tag`tRureal.Catalog.$Key" -or $Collision -cnotcontains "profile`t${Prefix}Profile") {
            throw "Missing tag or profile: $Key in $Phase"
        }
        $Fields = @("Rureal.Catalog.$Key")
        foreach ($Kind in 'Object', 'Trace') {
            $Pattern = '^channel\t' + $Prefix + $Kind + '\t([0-9]+)\t' + $Kind.ToLowerInvariant() + '\t([0-9]+)$'
            $Rows = @($Collision -cmatch $Pattern)
            if ($Rows.Count -ne 1) { throw "Missing or duplicate $Kind channel for $Key in $Phase" }
            $Columns = $Rows[0].Split("`t")
            $Fields += @($Columns[1], $Columns[2], $Columns[4])
        }
        $Fields += "${Prefix}Profile"
        $Result[$Key] = $Fields -join ':'
    }
    return $Result
}

function Get-ExpectedCatalogPlan([string] $Phase, [hashtable] $History) {
    $Rows = @($Phase)
    foreach ($Key in 'Keep', 'Old', 'Added', 'New') {
        if ($History[$Phase].ContainsKey($Key)) {
            $Rows += 'live:' + $History[$Phase][$Key]
        } elseif ($Key -eq 'Old') {
            $Rows += 'retired:' + $History['add']['Old']
        } elseif ($Key -eq 'New' -and $Phase -eq 'delete') {
            $Rows += 'retired:' + $History['rename']['New']
        }
    }
    return $Rows -join '+'
}

function Assert-CatalogConfigPreserved([string] $Expected, [string] $Actual) {
    # The Editor may append unrelated plugin sections; every fixture-authored line must survive in order.
    $Lines = [IO.File]::ReadAllLines($Actual)
    $Index = 0
    foreach ($Line in [IO.File]::ReadAllLines($Expected)) {
        if ($Line -ceq '') { continue }
        while ($Index -lt $Lines.Count -and $Lines[$Index] -cne $Line) { $Index++ }
        if ($Index -eq $Lines.Count) { throw "Fixture configuration drifted: $Line" }
        $Index++
    }
}

function Assert-CatalogAutomation([string] $Log) {
    $Test = 'Rureal.ContentSnapshotCatalogExport'
    $Prefix = '^(?:\[[^\]]*\]\s*)*LogAutomationController: (?:[A-Za-z]+: )?Test '
    $Events = @(Select-String -LiteralPath $Log -CaseSensitive -Pattern ($Prefix + '(?:Started|Completed)\.'))
    $Path = ' Path=\{' + [regex]::Escape($Test) + '\}\s*$'
    $Queue = @(Select-String -LiteralPath $Log -CaseSensitive -Pattern 'LogAutomationCommandLine: .*Automation Test Queue Empty\b')
    if ($Events.Count -ne 2 -or $Events[0].Line -cnotmatch ($Prefix + 'Started\..*' + $Path) -or
        $Events[1].Line -cnotmatch ($Prefix + 'Completed\. Result=\{Success\}.*' + $Path) -or
        $Queue.Count -ne 1 -or $Queue[0].LineNumber -le $Events[1].LineNumber -or
        $Queue[0].Line -cnotmatch 'Automation Test Queue Empty 1 tests performed\.\s*$') {
        throw "Expected one completed successful $Test and a drained queue: $Log"
    }
}
