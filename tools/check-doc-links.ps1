$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$rootPrefix = $root.TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
$missing = [System.Collections.Generic.List[string]]::new()
$directories = [System.Collections.Generic.Stack[string]]::new()
$directories.Push($root)
$files = while ($directories.Count -gt 0) {
    $directory = $directories.Pop()
    foreach ($item in Get-ChildItem -LiteralPath $directory -Force) {
        if ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
            continue
        }
        if ($item.PSIsContainer) {
            if ($item.Name -notin @('.git', 'reference', 'target')) {
                $directories.Push($item.FullName)
            }
        }
        elseif ($item.Extension -eq '.md' -and $item.Name -notmatch '^(\.env|session)') {
            $item
        }
    }
}

# A bare Markdown destination may contain balanced or escaped parentheses.
$destination = '(?<target><[^\r\n>]+>|(?:\\[^\r\n]|[^\s()\\]|(?<depth>\()|(?<-depth>\)))+(?(depth)(?!)))'
$title = '(?:"[^"\r\n]*"|''[^''\r\n]*''|\([^\r\n)]*\))'
$inlineLink = '(?<!\\)\[[^\r\n\]]*\]\(\s*' + $destination + '(?:\s+' + $title + ')?\s*\)'
# Footnotes use [^label]: and are not Markdown link reference definitions.
$referenceLink = '(?m)^ {0,3}\[(?!\^)[^\r\n\]]+\]:[ \t]*(?:\n[ \t]*)?' + $destination + '(?=\s|$)'

foreach ($file in $files) {
    $content = Get-Content -LiteralPath $file.FullName -Raw -Encoding UTF8
    $relativeFile = $file.FullName.Substring($rootPrefix.Length).Replace('\', '/')
    $cleanLines = [System.Collections.Generic.List[string]]::new()
    $fenceCharacter = $null
    $fenceLength = 0
    foreach ($lineText in ($content -split "`r?`n")) {
        if ($null -eq $fenceCharacter -and $lineText -match '^\s{0,3}(`{3,}|~{3,})') {
            $fenceCharacter = $Matches[1].Substring(0, 1)
            $fenceLength = $Matches[1].Length
            $cleanLines.Add('')
            continue
        }
        if ($null -ne $fenceCharacter) {
            if ($lineText -match '^\s{0,3}(`+|~+)\s*$') {
                $candidateFence = $Matches[1]
                if ($candidateFence.Substring(0, 1) -eq $fenceCharacter -and $candidateFence.Length -ge $fenceLength) {
                    $fenceCharacter = $null
                    $fenceLength = 0
                }
            }
            $cleanLines.Add('')
        }
        else {
            $cleanLines.Add($lineText)
        }
    }
    $content = $cleanLines -join "`n"
    $codeSpanEvaluator = [System.Text.RegularExpressions.MatchEvaluator] {
        param($match)
        [regex]::Replace($match.Value, '[^\r\n]', ' ')
    }
    $content = [regex]::Replace($content, '(?s)<!--.*?(?:-->|\z)|(?<!`)(?<ticks>`+)(?!`).*?(?<!`)\k<ticks>(?!`)', $codeSpanEvaluator)

    $linkMatches = @(
        [regex]::Matches($content, $inlineLink)
        [regex]::Matches($content, $referenceLink)
    )
    foreach ($match in $linkMatches) {
        $target = $match.Groups['target'].Value.Trim()
        if ($target.StartsWith('<') -and $target.EndsWith('>')) {
            $target = $target.Substring(1, $target.Length - 2)
        }
        if ($target -match '^(?:[a-zA-Z][a-zA-Z0-9+.-]*:|[/\\#])') {
            continue
        }

        $target = ($target -split '[?#]', 2)[0]
        if ([string]::IsNullOrWhiteSpace($target)) {
            continue
        }
        $target = [System.Uri]::UnescapeDataString(($target -replace '\\([!-/:-@\[-`{-~])', '$1'))
        $resolved = [System.IO.Path]::Combine($file.DirectoryName, $target)
        $isDirectoryLink = $target.EndsWith('/') -or $target.EndsWith('\')
        if (-not ([System.IO.File]::Exists($resolved) -or ($isDirectoryLink -and [System.IO.Directory]::Exists($resolved)))) {
            $line = ($content.Substring(0, $match.Index) -split "`n").Length
            $missing.Add("MISSING $relativeFile`:$line -> $target")
        }
    }
}

if ($missing.Count -gt 0) {
    $missing | ForEach-Object { Write-Output $_ }
    exit 1
}

Write-Output 'All relative Markdown links resolve to files.'
