# Generate the Obsidian git-history tree from every branch.
#
# Layout: COMMITS -> year -> month -> day -> one note per commit. Commit notes
# carry area tags instead of links to every changed file, which keeps the graph
# legible. Everything is written under docs/history/ and ignored by git.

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
    $raw = (git log --all --date=short --pretty=format:"%x1e%h%x1f%H%x1f%ad%x1f%an%x1f%s%x1f%D" --name-only) -join "`n"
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

$records = $raw -split [char]0x1e | Where-Object { $_.Trim() }
$noteByShort = @{}
$byDay = @{}
foreach ($record in $records) {
    $lines = $record.Trim() -split "`r?`n"
    $meta = $lines[0] -split [char]0x1f
    $short, $full, $date, $author, $subject = $meta[0..4]
    $refs = if ($meta.Count -gt 5) { $meta[5] } else { '' }
    $files = $lines | Select-Object -Skip 1 | Where-Object { $_.Trim() } | ForEach-Object { $_.Trim() }
    $areas = Get-Areas $files

    $safe = ($subject -replace '[\\/:*?"<>|]', ' ') -replace '\s+', ' '
    $name = "$short $($safe.Trim())"
    if ($name.Length -gt 100) {
        $name = $name.Substring(0, 100).TrimEnd()
    }
    $name += '.md'
    $noteByShort[$short] = $name
    $note = [System.Collections.Generic.List[string]]::new()
    $note.Add('---')
    $note.Add("commit: $short")
    $note.Add("date: $date")
    if ($areas.Count -gt 0) {
        $note.Add('tags:')
        foreach ($area in $areas) {
            $note.Add("  - area/$($area -replace '[/ ]', '-')")
        }
    }
    $note.Add('---')
    $note.Add('')
    $note.Add("# $subject")
    $note.Add('')
    $note.Add("- **Commit:** ``$full``")
    $note.Add("- **Date:** $date")
    $note.Add("- **Author:** $author")
    if ($refs) { $note.Add("- **Refs:** $refs") }
    if ($files.Count -gt 0) {
        $note.Add('')
        $note.Add('## Files')
        foreach ($file in $files) {
            $note.Add("- ``$file``")
        }
    }
    Write-Utf8 (Join-Path $dirs.commits $name) $note

    if (-not $byDay.ContainsKey($date)) {
        $byDay[$date] = [System.Collections.Generic.List[string]]::new()
    }
    $byDay[$date].Add("| [$short](<../commits/$name>) | $subject |")
}

$byMonth = @{}
foreach ($date in ($byDay.Keys | Sort-Object -Descending)) {
    $month = $date.Substring(0, 7)
    $year = $date.Substring(0, 4)
    $commits = $byDay[$date]
    $dayNote = @(
        '---',
        'tags:',
        '  - history/day',
        '---',
        '',
        "# $date",
        '',
        "[$month](../months/$month.md) - $($commits.Count) commits",
        '',
        '| Commit | Subject |',
        '| --- | --- |'
    ) + $commits
    Write-Utf8 (Join-Path $dirs.days "$date.md") $dayNote

    if (-not $byMonth.ContainsKey($month)) {
        $byMonth[$month] = [System.Collections.Generic.List[string]]::new()
    }
    $byMonth[$month].Add("| [$date](<../days/$date.md>) | $($commits.Count) |")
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
        '| Day | Commits |',
        '| --- | --- |'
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
$page = @(
    '# Commits',
    '',
    'Generated by `tools/generate-commits.ps1` (`just commits`) from **all branches**.',
    'The graph is a tree: this page points at years, years at months, months at',
    'days and days at the commit notes. Commit notes carry `area/...` tags instead',
    'of linking every file, so the graph stays readable.',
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
"Generated $($records.Count) commit notes across $($byDay.Count) days, $($byMonth.Count) months and $($byYear.Count) years"
