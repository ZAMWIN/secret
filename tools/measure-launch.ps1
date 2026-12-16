# LP-1: repeatable launch measurement.
#
# "Launch" here means: spawn the process -> its first visible client window.
# The window is the process window whose class is "Window Class" (winit's
# main-window class) and whose title contains "tg-rs"; the console window and
# winit's helper windows are ignored.
#
# Two figures come out of one run:
#   * window  - measured outside the app, from just before CreateProcess until
#               the window is visible (process start-up included; the .NET
#               launch adds a few ms).
#   * phases  - measured inside the app (`TG_RS_PERF=1`, ms since `run()`
#               started): worker_ready, bootstrap_done, first_dialogs,
#               status_online, window_opened.
# Use the phase marks to attribute time; use the external window figure for the
# "taskbar to window" claim.
#
# Run 1 of a freshly copied binary is the cold figure (file cache and antivirus
# have not seen it yet); later runs are warm. The script labels them "first"
# and "warm" and says which one may be quoted as cold. Report the same machine,
# the same build, the same argument list and the same renderer. The renderer is
# whatever the stored preference selects; force one with ICED_BACKEND when
# comparing builds. This measures the UI path only: `--mock` never waits for
# TDLib.
#
# Usage:
#   powershell -NoProfile -File tools/measure-launch.ps1
#   powershell -NoProfile -File tools/measure-launch.ps1 -Runs 7 -Perf
#   powershell -NoProfile -File tools/measure-launch.ps1 -Exe target\release\tg-rs.exe
param(
    [string]$Exe = 'target\release\tg-rs.exe',
    [string[]]$AppArgs = @('--mock'),
    [int]$Runs = 5,
    [switch]$Perf,
    [int]$SettleSeconds = 6,
    [int]$TimeoutSeconds = 30
)

$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not [System.IO.Path]::IsPathRooted($Exe)) {
    $Exe = Join-Path $root $Exe
}
if (-not (Test-Path $Exe)) {
    throw "executable not found: $Exe"
}
$Exe = (Resolve-Path $Exe).Path

Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading;

public static class TgLaunch
{
    public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    static extern bool EnumWindows(EnumProc callback, IntPtr extra);

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    static extern bool IsWindowVisible(IntPtr hWnd);

    [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
    static extern int GetClassName(IntPtr hWnd, StringBuilder text, int count);

    [System.Runtime.InteropServices.DllImport("user32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode)]
    static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int count);

    public static bool HasClientWindow(uint pid)
    {
        bool found = false;
        EnumWindows(delegate (IntPtr hWnd, IntPtr extra)
        {
            uint owner;
            GetWindowThreadProcessId(hWnd, out owner);
            if (owner != pid || !IsWindowVisible(hWnd)) return true;
            var cls = new StringBuilder(256);
            GetClassName(hWnd, cls, 256);
            if (cls.ToString() != "Window Class") return true;
            var title = new StringBuilder(256);
            GetWindowText(hWnd, title, 256);
            if (!title.ToString().Contains("tg-rs")) return true;
            found = true;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    static void Pump(StreamReader reader, string path)
    {
        string text;
        try { text = reader.ReadToEnd(); }
        catch (Exception) { text = ""; }
        try { File.WriteAllText(path, text); }
        catch (Exception) { }
    }

    /// Start the app, wait for its visible client window, then stop it.
    /// Returns the elapsed ms from just before CreateProcess, or -1.
    /// The stdout and stderr text lands in outLog / errLog.
    public static int LaunchWait(string exe, string arguments, string outLog,
        string errLog, int timeoutMs, int settleMs)
    {
        var info = new ProcessStartInfo(exe, arguments)
        {
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            CreateNoWindow = false,
        };
        var watch = Stopwatch.StartNew();
        var process = new Process { StartInfo = info };
        StreamReader stdout = null, stderr = null;
        Thread outThread = null, errThread = null;
        int found = -1;
        try
        {
            process.Start();
            stdout = process.StandardOutput;
            stderr = process.StandardError;
            outThread = new Thread(() => Pump(stdout, outLog)) { IsBackground = true };
            errThread = new Thread(() => Pump(stderr, errLog)) { IsBackground = true };
            outThread.Start();
            errThread.Start();
            while (watch.ElapsedMilliseconds < timeoutMs)
            {
                if (process.HasExited) break;
                if (HasClientWindow((uint)process.Id))
                {
                    found = (int)watch.ElapsedMilliseconds;
                    break;
                }
                Thread.Sleep(1);
            }
            if (settleMs > 0 && found >= 0 && !process.HasExited)
            {
                Thread.Sleep(settleMs);
            }
        }
        finally
        {
            try { if (!process.HasExited) process.Kill(); } catch (Exception) { }
            // The pumps finish when the killed process closes its pipes.
            if (outThread != null) outThread.Join(4000);
            if (errThread != null) errThread.Join(4000);
            process.Dispose();
        }
        return found;
    }

    /// The "window_opened" phase mark from a perf log, in ms (or -1).
    public static double InProcessWindowMs(string logText)
    {
        const string Needle = "event=\"window_opened\" elapsed_ms=";
        int at = logText.IndexOf(Needle, StringComparison.Ordinal);
        if (at < 0) return -1.0;
        int start = at + Needle.Length;
        int end = start;
        while (end < logText.Length && (char.IsDigit(logText[end]) || logText[end] == '.')) end++;
        double value;
        if (double.TryParse(logText.Substring(start, end - start),
            System.Globalization.NumberStyles.Float,
            System.Globalization.CultureInfo.InvariantCulture, out value))
        {
            return value;
        }
        return -1.0;
    }
}
'@

function Remove-Ansi([string]$Text) {
    return [regex]::Replace($Text, '\x1b\[[0-9;]*m', '')
}

function Join-Logs([string]$OutLog, [string]$ErrLog) {
    $text = ''
    foreach ($path in @($OutLog, $ErrLog)) {
        if (Test-Path $path) {
            $text = $text + (Get-Content -LiteralPath $path -Raw -ErrorAction SilentlyContinue) + "`n"
        }
    }
    return Remove-Ansi $text
}

$perfLines = [System.Collections.Generic.List[string]]::new()
$results = [System.Collections.Generic.List[object]]::new()
$previousPerf = $env:TG_RS_PERF
if ($Perf) {
    $env:TG_RS_PERF = '1'
}

try {
    for ($run = 1; $run -le $Runs; $run++) {
        $outLog = Join-Path ([System.IO.Path]::GetTempPath()) "tg-rs-launch-$run.log"
        $errLog = $outLog + '.err'
        Remove-Item $outLog, $errLog -Force -ErrorAction SilentlyContinue
        $settleMs = if ($Perf) { $SettleSeconds * 1000 } else { 0 }
        $windowMs = [TgLaunch]::LaunchWait($Exe, ($AppArgs -join ' '), $outLog, $errLog,
            $TimeoutSeconds * 1000, $settleMs)
        $text = Join-Logs $outLog $errLog
        $insideMs = [int][Math]::Round([TgLaunch]::InProcessWindowMs($text))
        $label = if ($run -eq 1) { 'first' } else { 'warm' }
        $results.Add([pscustomobject]@{
            Run = $run; Kind = $label; WindowMs = $windowMs; InProcessMs = $insideMs
        })
        if ($Perf) {
            foreach ($line in $text -split "`r?`n") {
                if ($line -match 'startup phase|performance timing') {
                    $perfLines.Add("run $run  " + $line.Trim())
                }
            }
        }
        Start-Sleep -Milliseconds 500
    }
}
finally {
    if ($Perf) {
        if ($null -eq $previousPerf) {
            Remove-Item Env:TG_RS_PERF -ErrorAction SilentlyContinue
        }
        else {
            $env:TG_RS_PERF = $previousPerf
        }
    }
}

$results | Format-Table -AutoSize | Out-String | Write-Output

function Describe([object[]]$items) {
    $values = @($items | Where-Object { $_.WindowMs -ge 0 } | ForEach-Object { $_.WindowMs } | Sort-Object)
    if ($values.Count -eq 0) { return $null }
    $median = $values[[int][Math]::Floor($values.Count / 2)]
    return ("min {0} ms, median {1} ms, max {2} ms over {3} run(s)" -f `
        $values[0], $median, $values[$values.Count - 1], $values.Count)
}

$warm = @($results | Where-Object { $_.Kind -eq 'warm' })
$warmText = Describe $warm
if ($warmText) { Write-Output ("warm window: " + $warmText) }
$first = $results[0]
if ($first.WindowMs -ge 0) {
    Write-Output ("first window: {0} ms (in-process window_opened {1} ms)" -f $first.WindowMs, $first.InProcessMs)
}
Write-Output 'note: "first" is cold only when this binary was freshly copied or not loaded since boot;'
Write-Output '      otherwise quote the warm numbers and say so. Same machine, build, renderer, arguments.'

if ($perfLines.Count -gt 0) {
    Write-Output ''
    Write-Output 'startup phases (ms since the process clock started in run(), TG_RS_PERF=1):'
    $perfLines | ForEach-Object { Write-Output $_ }
}

$missing = @($results | Where-Object { $_.WindowMs -lt 0 }).Count
if ($missing -gt 0) {
    Write-Error "no client window appeared in $missing run(s)"
    exit 1
}
