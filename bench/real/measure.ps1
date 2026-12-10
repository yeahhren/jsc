param([string]$Exe, [string]$ArgLine = "")
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class PeakMem {
  [StructLayout(LayoutKind.Sequential)]
  public struct PMC { public uint cb; public uint PageFaultCount; public UIntPtr PeakWorkingSetSize; public UIntPtr WorkingSetSize; public UIntPtr QuotaPeakPagedPoolUsage; public UIntPtr QuotaPagedPoolUsage; public UIntPtr QuotaPeakNonPagedPoolUsage; public UIntPtr QuotaNonPagedPoolUsage; public UIntPtr PagefileUsage; public UIntPtr PeakPagefileUsage; }
  [DllImport("psapi.dll", SetLastError = true)]
  static extern bool GetProcessMemoryInfo(IntPtr h, out PMC c, uint size);
  public static ulong Peak(IntPtr h) { PMC c; c.cb = (uint)Marshal.SizeOf(typeof(PMC)); if (!GetProcessMemoryInfo(h, out c, c.cb)) return 0; return (ulong)c.PeakWorkingSetSize; }
}
"@
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $Exe
$psi.Arguments = $ArgLine
$psi.UseShellExecute = $false
$psi.RedirectStandardOutput = $true
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$p = [System.Diagnostics.Process]::Start($psi)
$h = $p.Handle
$out = $p.StandardOutput.ReadToEnd()
$p.WaitForExit()
$sw.Stop()
$peak = [PeakMem]::Peak($h)
$out.TrimEnd()
"#meta exit=$($p.ExitCode) wall_ms=$($sw.ElapsedMilliseconds) peak_kb=$([math]::Round($peak / 1024))"
