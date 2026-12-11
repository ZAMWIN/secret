# Generate the Obsidian git-history tree from every branch.
#
# Layout: COMMITS -> year -> month -> day -> one note per commit. Commit notes
# carry area/type tags, per-file +/- stats and previous/next links along the
# first-parent chain, so the graph reads as a timeline instead of loose
# leaves. A Canvas timeline (docs/history/commits/timeline.canvas) lays the
# main first-parent history out by day. Everything generated lives under
# docs/history/ (plus docs/COMMITS.md) and is ignored by git.

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$history = Join-Path $root 'docs/history'
$dirs = @{
    commits = Join-Path $history 'commits'
    days    = Join-Path $history 'days'
    months  = Join-Path $history 'months'
    years   = Join-Path $history 'years'
}
foreach ($dir in $dirs.Values) {
    New-Item -ItemType Directory -Force $dir | Out-Null
    Get-ChildItem $dir -Filter *.md -ErrorAction SilentlyContinue | Remove-Item -Force
}

Push-Location $root
try {
    $raw = (git log --all --date=short --pretty=format:"%x1e%h%x1f%H%x1f%ad%x1f%an%x1f%s%x1f%D%x1f%p" --numstat) -join "`n"
    $mainRaw = (git log main --first-parent --date=short --pretty=format:"%x1e%h%x1f%ad%x1f%s") -join "`n"
    $branches = git branch -a --format='%(refname:short) %(objectname:short)'
} finally {
    Pop-Location
}

function Write-Utf8($path, $lines) {
    [System.IO.File]::WriteAllText($path, (@($lines) -join "`r`n"))
}

function Get-Areas($files) {
    $areas = [System.Collections.Generic.SortedSet[string]]::new()
    foreach ($file in $files) {
        $parts = $file -split '/'
        $area = if ($parts.Count -gt 2 -and $parts[0] -eq 'crates') {
            "crates/$($parts[1])"
        } elseif ($parts.Count -gt 1) {
            $parts[0]
        } else {
            'root'
        }
        $areas.Add($area) | Out-Null
    }
    return $areas
}

function Get-Type($subject) {
    if ($subject -match '^(feat|fix|docs|refactor|chore|test|style|perf|build|ci)(\(|:|!)') {
        return $Matches[1]
    }
    return 'other'
}

function Escape-Cell($text) {
    return ($text -replace '\|', '\|')
}

# Pass 1: collect records (numstat lines are "add<TAB>del<TAB>path").
$records = $raw -split [char]0x1e | Where-Object { $_.Trim() }
$commits = [System.Collections.Generic.List[object]]::new()
foreach ($record in $records) {
    $lines = $record.Trim() -split "`r?`n"
    $meta = $lines[0] -split [char]0x1f
    $short, $full, $date, $author, $subject = $meta[0..4]
    $refs = if ($meta.Count -gt 5) { $meta[5] } else { '' }
    $parentsRaw = if ($meta.Count -gt 6) { $meta[6] } else { '' }
    $parentShort = if ($parentsRaw.Trim()) { ($parentsRaw.Trim() -split '\s+')[0] } else { '' }

    $files = [System.Collections.Generic.List[object]]::new()
    $insertions = 0
    $deletions = 0
    foreach ($line in ($lines | Select-Object -Skip 1)) {
        $entry = $line.Trim()
        if (-not $entry) { continue }
        $cols = $entry -split "`t"
        if ($cols.Count -ge 3) {
            $add = if ($cols[0] -match '^\d+$') { [int]$cols[0] } else { 0 }
            $del = if ($cols[1] -match '^\d+$') { [int]$cols[1] } else { 0 }
            $insertions += $add
            $deletions += $del
            $files.Add([pscustomobject]@{ Path = $cols[2]; Add = $add; Del = $del })
        } else {
            $files.Add([pscustomobject]@{ Path = $entry; Add = 0; Del = 0 })
        }
    }

    $safe = ($subject -replace '[\\/:*?"<>|]', ' ') -replace '\s+', ' '
    $name = "$short $($safe.Trim())"
    if ($name.Length -gt 100) {
        $name = $name.Substring(0, 100).TrimEnd()
    }
    $name += '.md'

    $commits.Add([pscustomobject]@{
        Short      = $short
        Full       = $full
        Date       = $date
        Author     = $author
        Subject    = $subject
        Refs       = $refs
        Parent     = $parentShort
        Files      = $files
        Insertions = $insertions
        Deletions  = $deletions
        Type       = Get-Type $subject
        Areas      = Get-Areas @($files | ForEach-Object { $_.Path })
        NoteName   = $name
    })
}

$noteByShort = @{}
foreach ($commit in $commits) { $noteByShort[$commit.Short] = $commit.NoteName }

# Next link: invert first-parent edges (first child wins).
$nextByShort = @{}
foreach ($commit in $commits) {
    if ($commit.Parent -and -not $nextByShort.ContainsKey($commit.Parent)) {
        $nextByShort[$commit.Parent] = $commit.Short
    }
}

function Note-Link([string]$Short) {
    if ($noteByShort.ContainsKey($Short)) {
        return "[[$($noteByShort[$Short] -replace '\.md$', '')|$Short]]"
    }
    return $Short
}

# Pass 2: write commit notes with prev/next chain links.
$byDay = @{}
$typeTotals = @{}
foreach ($commit in $commits) {
    $note = [System.Collections.Generic.List[string]]::new()
    $note.Add('---')
    $note.Add("commit: $($commit.Short)")
    $note.Add("date: $($commit.Date)")
    $note.Add("type: $($commit.Type)")
    $note.Add("files: $($commit.Files.Count)")
    $note.Add("insertions: $($commit.Insertions)")
    $note.Add("deletions: $($commit.Deletions)")
    $tags = [System.Collections.Generic.List[string]]::new()
    $tags.Add("type/$($commit.Type)")
    foreach ($area in $commit.Areas) {
        $tags.Add("area/$($area -replace '[/ ]', '-')")
    }
    if ($tags.Count -gt 0) {
        $note.Add('tags:')
        foreach ($tag in $tags) { $note.Add("  - $tag") }
    }
    $note.Add('---')
    $note.Add('')
    $note.Add("# $($commit.Subject)")
    $note.Add('')
    $note.Add("- **Commit:** ``$($commit.Full)``")
    $note.Add("- **Date:** $($commit.Date)")
    $note.Add("- **Author:** $($commit.Author)")
    $note.Add("- **Type:** $($commit.Type)")
    $note.Add("- **Changed:** $($commit.Files.Count) files, +$($commit.Insertions) -$($commit.Deletions)")
    if ($commit.Refs) { $note.Add("- **Refs:** $($commit.Refs)") }
    $chain = [System.Collections.Generic.List[string]]::new()
    if ($commit.Parent -and $noteByShort.ContainsKey($commit.Parent)) {
        $chain.Add("Previous: $(Note-Link $commit.Parent)")
    }
    if ($nextByShort.ContainsKey($commit.Short)) {
        $chain.Add("Next: $(Note-Link $nextByShort[$commit.Short])")
    }
    if ($chain.Count -gt 0) {
        $note.Add("- **Chain:** $($chain -join ' - ')")
    }
    if ($commit.Files.Count -gt 0) {
        $note.Add('')
        $note.Add('## Files')
        foreach ($file in $commit.Files) {
            $note.Add("- ``$($file.Path)`` (+$($file.Add) -$($file.Del))")
        }
    }
    Write-Utf8 (Join-Path $dirs.commits $commit.NoteName) $note

    if (-not $byDay.ContainsKey($commit.Date)) {
        $byDay[$commit.Date] = [System.Collections.Generic.List[object]]::new()
    }
    $byDay[$commit.Date].Add($commit)
    if (-not $typeTotals.ContainsKey($commit.Type)) { $typeTotals[$commit.Type] = 0 }
    $typeTotals[$commit.Type]++
}

$byMonth = @{}
foreach ($date in ($byDay.Keys | Sort-Object -Descending)) {
    $month = $date.Substring(0, 7)
    $dayCommits = $byDay[$date]
    $typeCounts = @{}
    foreach ($commit in $dayCommits) {
        if (-not $typeCounts.ContainsKey($commit.Type)) { $typeCounts[$commit.Type] = 0 }
        $typeCounts[$commit.Type]++
    }
    $typeSummary = ($typeCounts.GetEnumerator() | Sort-Object Name |
        ForEach-Object { "$($_.Key)x$($_.Value)" }) -join ' - '
    $rows = foreach ($commit in $dayCommits) {
        "| [$($commit.Short)](<../commits/$($commit.NoteName)>) | $($commit.Type) | $(Escape-Cell $commit.Subject) | $($commit.Files.Count) |"
    }
    $dayNote = @(
        '---',
        'tags:',
        '  - history/day',
        '---',
        '',
        "# $date",
        '',
        "[$month](../months/$month.md) - $($dayCommits.Count) commits",
        '',
        $typeSummary,
        '',
        '| Commit | Type | Subject | Files |',
        '| --- | --- | --- | ---: |'
    ) + $rows
    Write-Utf8 (Join-Path $dirs.days "$date.md") $dayNote

    if (-not $byMonth.ContainsKey($month)) {
        $byMonth[$month] = [System.Collections.Generic.List[string]]::new()
    }
    $byMonth[$month].Add("| [$date](<../days/$date.md>) | $($dayCommits.Count) | $typeSummary |")
}

$byYear = @{}
foreach ($month in ($byMonth.Keys | Sort-Object -Descending)) {
    $year = $month.Substring(0, 4)
    $days = $byMonth[$month]
    $monthNote = @(
        '---',
        'tags:',
        '  - history/month',
        '---',
        '',
        "# $month",
        '',
        "[$year](../years/$year.md) - $($days.Count) active days",
        '',
        '| Day | Commits | Types |',
        '| --- | --- | --- |'
    ) + $days
    Write-Utf8 (Join-Path $dirs.months "$month.md") $monthNote

    if (-not $byYear.ContainsKey($year)) {
        $byYear[$year] = [System.Collections.Generic.List[string]]::new()
    }
    $byYear[$year].Add("| [$month](<../months/$month.md>) | $($days.Count) |")
}

foreach ($year in ($byYear.Keys | Sort-Object -Descending)) {
    $months = $byYear[$year]
    $yearNote = @(
        '---',
        'tags:',
        '  - history/year',
        '---',
        '',
        "# $year",
        '',
        '[All commits](../../COMMITS.md)',
        '',
        '| Month | Active days |',
        '| --- | --- |'
    ) + $months
    Write-Utf8 (Join-Path $dirs.years "$year.md") $yearNote
}

$branchRows = foreach ($line in @($branches)) {
    $parts = $line -split ' '
    if ($parts.Count -lt 2) { continue }
    $branch = $parts[0]
    $tip = $parts[1]
    if ($tip -and $noteByShort.ContainsKey($tip)) {
        $note = $noteByShort[$tip]
        "| $branch | [$tip](<history/commits/$note>) |"
    } else {
        "| $branch | $tip |"
    }
}
$yearRows = foreach ($year in ($byYear.Keys | Sort-Object -Descending)) {
    "| [$year](<history/years/$year.md>) | $($byYear[$year].Count) months |"
}
$typeRows = foreach ($type in ($typeTotals.GetEnumerator() | Sort-Object Value -Descending)) {
    "| $($type.Key) | $($type.Value) |"
}
$latest = $commits | Select-Object -First 15
$latestRows = foreach ($commit in $latest) {
    "| [$($commit.Short)](<history/commits/$($commit.NoteName)>) | $($commit.Date) | $($commit.Type) | $(Escape-Cell $commit.Subject) |"
}
$dateRange = ($commits | Measure-Object -Property Date -Minimum -Maximum)
$page = @(
    '# Commits',
    '',
    'Generated by `tools/generate-commits.ps1` (`just commits`) from **all branches**.',
    'The graph is a tree: this page points at years, years at months, months at',
    'days and days at the commit notes. Commit notes link Previous/Next along',
    'the first-parent chain and carry `type/...` + `area/...` tags plus per-file',
    '+/- stats. Open `history/commits/timeline.canvas` for the visual timeline.',
    '',
    "$($commits.Count) commits - $($dateRange.Minimum) -> $($dateRange.Maximum)",
    '',
    '## Latest 15',
    '',
    '| Commit | Date | Type | Subject |',
    '| --- | --- | --- | --- |'
) + $latestRows + @(
    '',
    '## By type',
    '',
    '| Type | Commits |',
    '| --- | ---: |'
) + $typeRows + @(
    '',
    '## Branches',
    '',
    '| Branch | Tip |',
    '| --- | --- |'
) + $branchRows + @(
    '',
    '## Years',
    '',
    '| Year | Span |',
    '| --- | --- |'
) + $yearRows
Write-Utf8 (Join-Path $root 'docs/COMMITS.md') $page

# Canvas timeline: main first-parent history, one column per day (oldest left).
$mainRecords = $mainRaw -split [char]0x1e | Where-Object { $_.Trim() }
$mainCommits = foreach ($record in $mainRecords) {
    $meta = $record.Trim() -split [char]0x1f
    if ($meta.Count -ge 3) {
        [pscustomobject]@{ Short = $meta[0]; Date = $meta[1]; Subject = $meta[2] }
    }
}
# git log is newest-first; reversing keeps true intra-day order.
[array]::Reverse($mainCommits)
$daysSorted = @($mainCommits | Select-Object -ExpandProperty Date -Unique)
$dayIndex = @{}
for ($i = 0; $i -lt $daysSorted.Count; $i++) { $dayIndex[$daysSorted[$i]] = $i }
$perDay = @{}
$nodes = [System.Collections.Generic.List[object]]::new()
$edges = [System.Collections.Generic.List[object]]::new()
$previousId = $null
foreach ($commit in $mainCommits) {
    if (-not $perDay.ContainsKey($commit.Date)) { $perDay[$commit.Date] = 0 }
    $row = $perDay[$commit.Date]
    $perDay[$commit.Date]++
    $id = "c-$($commit.Short)"
    $subject = $commit.Subject
    if ($subject.Length -gt 90) { $subject = $subject.Substring(0, 90) }
    $nodes.Add([ordered]@{
        id     = $id
        type   = 'text'
        text   = "**$($commit.Short)**`n$subject`n`n$($commit.Date)"
        x      = [int]($dayIndex[$commit.Date] * 340)
        y      = [int]($row * 110)
        width  = 320
        height = 96
    })
    if ($previousId) {
        $edges.Add([ordered]@{
            id        = "e-$previousId-$id"
            fromNode  = $previousId
            toNode    = $id
            fromSide  = 'right'
            toSide    = 'left'
        })
    }
    $previousId = $id
}
$canvas = [ordered]@{ nodes = $nodes; edges = $edges }
$canvasPath = Join-Path $dirs.commits 'timeline.canvas'
[System.IO.File]::WriteAllText($canvasPath, ($canvas | ConvertTo-Json -Depth 5))

"Generated $($commits.Count) commit notes across $($byDay.Count) days, $($byMonth.Count) months and $($byYear.Count) years; canvas $($mainCommits.Count) nodes"
