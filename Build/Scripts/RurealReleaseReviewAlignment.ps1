#Requires -Version 7.0
# M6-06: read the two existing tables, never a copied count or list of exceptions.
# Deliberately restricted Markdown: single-line rows, literal pipes as separators.
function Get-ReviewTable([string[]] $Lines, [string] $Header, [int] $Width) {
    $Start = [array]::IndexOf($Lines, $Header)
    if ($Start -lt 0 -or [array]::LastIndexOf($Lines, $Header) -ne $Start -or
        $Lines[$Start + 1] -cne ('|' + (' --- |' * $Width))) {
        throw "Missing, repeated or malformed alignment header: $Header"
    }
    $Row = $Start + 2
    while ($Row -lt $Lines.Length -and $Lines[$Row].StartsWith('|')) {
        $Line = $Lines[$Row++]
        $Cells = $Line.Trim('|').Split('|').Trim()
        if (-not $Line.EndsWith('|') -or $Cells.Length -ne $Width -or $Cells -contains '') {
            throw "Malformed alignment row: $Line"
        }
        ,$Cells
    }
    if ($Row -eq $Start + 2) { throw "Empty alignment table: $Header" }
}

function Get-ReviewAlignment([string[]] $Lines, [string[]] $Analysis, [string] $Roadmap) {
    $Ids = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($Match in [regex]::Matches($Roadmap, '(?m)^[ \t]*- \[[ xX]\] `(M\d+-\d{2})`')) {
        $null = $Ids.Add($Match.Groups[1].Value)
    }
    $Start = [array]::IndexOf($Analysis, '## 边界情况全集（核对清单）')
    if ($Start -lt 0 -or $Start -ne [array]::LastIndexOf($Analysis, $Analysis[$Start])) {
        throw 'Expected one UnrealSharp boundary checklist.'
    }
    $Remaining = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $Area = ''
    for ($i = $Start + 1; $i -lt $Analysis.Length; $i++) {
        $Line = $Analysis[$i].Trim()
        if ($Line.StartsWith('## ')) { break }
        if (!$Line) { continue }
        if ($Line -cmatch '^### (.+)$') { $Area = $Matches[1]; continue }
        # An unchecked reference item still belongs to the denominator.
        if (!$Area -or $Line -cnotmatch '^- \[[ xX]\] (.+)$' -or !$Remaining.Add("$Area|$($Matches[1])")) {
            throw "Malformed or duplicate checklist item: $Line"
        }
    }
    $Candidates = [ordered] @{}
    $Header = '| UE 能力 | 清单 ID | 候选夹具 | 策略 | 导出 / IR | 发射 | 编译 | 行为验证 |'
    foreach ($Cells in @(Get-ReviewTable $Lines $Header 8)) {
        $Id = $Cells[1].Trim('`')
        if (!$Ids.Contains($Id) -or $Candidates.Contains($Cells[0])) { throw "Invalid trace: $Cells" }
        $Candidates.Add($Cells[0], $Id)
    }
    $Header = '| 领域 | UnrealSharp 清单项 | 清单 ID | Rureal 去向与证据 |'
    $Open = 0
    $Differences = @(foreach ($Cells in @(Get-ReviewTable $Lines $Header 4)) {
        $Key = "$($Cells[0])|$($Cells[1])"
        $Id = $Cells[2].Trim('`')
        if (!$Remaining.Remove($Key)) { throw "Duplicate or unexpected alignment item: $Key" }
        if (!$Ids.Contains($Id) -or $Cells[3] -cnotmatch '^\*\*(支持(?:且更宽)?|部分支持|待实现|排除)(（[^）]+）)?。\*\* (\S.*)$') {
            throw "Missing roadmap ID, classification or basis: $Key"
        }
        $State = if ($Matches[1] -eq '支持且更宽') { '支持' } else { $Matches[1] }
        $Reason = $Matches[2]
        $NoEvidence = $Cells[3] -match '无证据|未验证|缺乏证据|待实现|未实现|未运行|跳过|NotRun|Skipped|TBD'
        if ($State -eq '排除' -and (!$Reason -or $NoEvidence)) { throw "Unsubstantiated exclusion: $Key" }
        if ($State -eq '支持' -and $NoEvidence) { throw "Unsubstantiated support: $Key" }
        if ($State -in '待实现', '部分支持') { $Open++ }
        [ordered] @{ area = $Cells[0]; item = $Cells[1]; id = $Id; classification = $State; basis = $Cells[3] }
    })
    if ($Remaining.Count) { throw "Missing alignment items: $($Remaining -join ', ')" }
    # A blank line in either table must not silently truncate the inventory.
    $TableLines = @($Lines | Where-Object { $_.TrimStart().StartsWith('|') })
    if ($TableLines.Count -ne 4 + $Candidates.Count + $Differences.Count) { throw 'Unparsed alignment rows' }
    [ordered] @{ candidates = $Candidates; differences = $Differences; openCount = $Open; roadmapIds = $Ids }
}
