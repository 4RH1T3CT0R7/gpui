param([string]$Label)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Disposable desktop only' }
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class Desktop {
    [DllImport("user32")] public static extern bool ShowWindowAsync(IntPtr h, int cmd);
    [DllImport("user32")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] public static extern bool IsZoomed(IntPtr h);
    [DllImport("user32")] public static extern bool ClientToScreen(IntPtr h, ref System.Drawing.Point p);
    [DllImport("dwmapi")] public static extern int DwmFlush();
}
'@ -ReferencedAssemblies System.Drawing.Primitives
New-Item -ItemType Directory captures -Force | Out-Null
[Environment]::OSVersion.Version
$other = [Windows.Forms.Form]::new()
$other.StartPosition = 'Manual'
$other.Location = [Drawing.Point]::new(0,0)
$other.Size = [Drawing.Size]::new(140,90)
$other.Show()
$failures = @()
$env:PROBE_PARENT = "$PID"
function Capture($state) {
    $name = "$Label-$mode-$theme-$state"
    $max = $state -eq 'maximized'
    $active = $state -ne 'inactive'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $stable = 0
    $last = ''
    do {
        [Windows.Forms.Application]::DoEvents()
        [void][Desktop]::DwmFlush()
        $p = [Drawing.Point]::new(0,0)
        if (![Desktop]::ClientToScreen($h,[ref]$p)) { throw "No client $name" }
        $offset = if ($max) { 0 } else { 6 }
        $image = [Drawing.Bitmap]::new(320,96)
        $g = [Drawing.Graphics]::FromImage($image)
        try { $g.CopyFromScreen($p.X-$offset,$p.Y-$offset,0,0,$image.Size) } finally { $g.Dispose() }
        $rows = (0..4 | ForEach-Object { $image.GetPixel(200,($offset+$_)).Name }) -join ','
        $focused = [Desktop]::GetForegroundWindow() -eq $h
        $target = if ($active) { $h } else { $other.Handle }
        $ready = [Desktop]::GetForegroundWindow() -eq $target -and [Desktop]::IsZoomed($h) -eq $max -and $rows.Contains('ff0000ff')
        if ($ready -and $last -eq $rows) { $stable++ } else { $stable = 0 }
        $last = $rows
        if ($stable -ge 6 -or $clock.Elapsed.TotalSeconds -gt 10) { break }
        $image.Dispose()
    } while ($true)
    $image.Save("$pwd/captures/$name.png",[Drawing.Imaging.ImageFormat]::Png)
    $image.Dispose()
    "$name origin=$p active=$focused maximized=$([Desktop]::IsZoomed($h)) rows=$rows" |
        Tee-Object -FilePath captures/results.txt -Append
    $blueRow = if ($Label -eq 'before' -or $max) { 0 } else { 1 }
    if (!$ready -or $stable -lt 6 -or ($rows -split ',').IndexOf('ff0000ff') -ne $blueRow) {
        $script:failures += $name
    }
}
foreach ($mode in 'composition','hwnd') {
    $env:GPUI_DISABLE_DIRECT_COMPOSITION = if ($mode -eq 'hwnd') { '1' } else { '0' }
    foreach ($theme in 'light','dark') {
        $env:PROBE_THEME = $theme
        $proc = Start-Process source/target/debug/examples/hello_world.exe -PassThru
        try {
            $clock = [Diagnostics.Stopwatch]::StartNew()
            do {
                [Windows.Forms.Application]::DoEvents()
                [void][Desktop]::DwmFlush()
                $proc.Refresh()
                $h = $proc.MainWindowHandle
                if ($proc.HasExited -or $clock.Elapsed.TotalSeconds -gt 30) { throw 'No GPUI window' }
            } until ($h -ne 0)
            [void][Desktop]::SetForegroundWindow($h)
            Capture active
            if (![Desktop]::SetForegroundWindow($other.Handle)) {
                [void][Desktop]::ShowWindowAsync($h,6)
                $clock = [Diagnostics.Stopwatch]::StartNew()
                while ([Desktop]::GetForegroundWindow() -eq $h -and $clock.Elapsed.TotalSeconds -lt 3) {
                    [Windows.Forms.Application]::DoEvents()
                    [void][Desktop]::DwmFlush()
                }
                $other.Activate()
                [void][Desktop]::ShowWindowAsync($h,4)
            }
            Capture inactive
            [void][Desktop]::SetForegroundWindow($h)
            [void][Desktop]::ShowWindowAsync($h,3)
            Capture maximized
            [void][Desktop]::ShowWindowAsync($h,9)
            Capture restored
        } finally {
            if (!$proc.HasExited) { $proc.Kill() }
        }
    }
}
$other.Dispose()
if ($failures.Count) { throw "Unexpected captures: $failures" }
