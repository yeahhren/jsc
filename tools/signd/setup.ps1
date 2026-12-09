[CmdletBinding()]
param(
  [string]$Thumbprint = "",
  [string]$Repo = "yeahhren/overture"
)

$ErrorActionPreference = "Stop"
$home_ = Join-Path $env:LOCALAPPDATA "overture-signd"
New-Item -ItemType Directory -Force -Path $home_ | Out-Null

$cert = $null
if ($Thumbprint) {
  $cert = Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.Thumbprint -eq $Thumbprint.Replace(" ", "").ToUpper() } | Select-Object -First 1
} else {
  $found = @(Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.EnhancedKeyUsageList.ObjectId -contains "1.3.6.1.5.5.7.3.3" -and $_.NotAfter -gt (Get-Date) })
  if ($found.Count -eq 1) { $cert = $found[0] }
  elseif ($found.Count -gt 1) { throw "several code signing certificates found; pass -Thumbprint" }
}
if (-not $cert) { throw "no code signing certificate found; insert the hardware token" }

$info = certutil -user -store my $cert.Thumbprint
$provider = ($info | Select-String "Provider = (.+)$").Matches[0].Groups[1].Value.Trim()
$container = ($info | Select-String "Key Container = (.+)$").Matches[0].Groups[1].Value.Trim()

$config = [ordered]@{
  thumbprint = $cert.Thumbprint
  csp = $provider
  container = $container
  repository = $Repo
  port = 8443
}
$config | ConvertTo-Json | Set-Content -Encoding utf8 (Join-Path $home_ "config.json")

$secure = Read-Host "Token PIN (stored encrypted for this Windows user only)" -AsSecureString
$secure | ConvertFrom-SecureString | Set-Content -Encoding ascii (Join-Path $home_ "pin.bin")
icacls (Join-Path $home_ "pin.bin") /inheritance:r /grant:r "$($env:USERNAME):(R,W)" | Out-Null

$run = Join-Path $PSScriptRoot "run.ps1"
$action = New-ScheduledTaskAction -Execute "powershell.exe" -Argument "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$run`" -Repo $Repo"
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $env:USERNAME
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -RestartCount 99 -RestartInterval (New-TimeSpan -Minutes 1) -ExecutionTimeLimit ([TimeSpan]::Zero)
Register-ScheduledTask -TaskName "overture-signd" -Action $action -Trigger $trigger -Settings $settings -Description "Overture release signing service" -Force | Out-Null
Start-ScheduledTask -TaskName "overture-signd"
Write-Host "configured for $($cert.Subject.Split(',')[0]); the service starts at every logon"
