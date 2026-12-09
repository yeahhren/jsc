[CmdletBinding()]
param(
  [string]$Repo = "yeahhren/overture",
  [int]$Port = 8443
)

$ErrorActionPreference = "Continue"
$dir = $PSScriptRoot
$home_ = Join-Path $env:LOCALAPPDATA "overture-signd"
New-Item -ItemType Directory -Force -Path $home_ | Out-Null
$log = Join-Path $home_ "service.log"
$tailscale = "C:\Program Files\Tailscale\tailscale.exe"

function Invoke-Limited([string]$file, [string[]]$arguments, [int]$seconds) {
  $out = Join-Path $home_ "tool.out"
  $p = Start-Process -FilePath $file -ArgumentList $arguments -RedirectStandardOutput $out -RedirectStandardError "$out.err" -PassThru -WindowStyle Hidden
  if (-not $p.WaitForExit($seconds * 1000)) {
    Stop-Process -Id $p.Id -Force
    return $false
  }
  $p.ExitCode -eq 0
}

function Publish-Url {
  if (-not (Invoke-Limited $tailscale @("funnel", "--bg", "--https=443", "http://127.0.0.1:$Port") 20)) {
    "funnel unavailable: enable Funnel for this device in the Tailscale admin console" | Add-Content $log
    return
  }
  $dns = ((& $tailscale status --json | ConvertFrom-Json).Self.DNSName).TrimEnd(".")
  if ($dns) {
    gh variable set SIGNING_URL --body "https://$dns" --repo $Repo *> $null
  }
}

while ($true) {
  $node = Start-Process -FilePath "node" -ArgumentList "`"$(Join-Path $dir 'signd.mjs')`"" -RedirectStandardOutput $log -RedirectStandardError "$log.err" -PassThru -WindowStyle Hidden
  Publish-Url
  $node.WaitForExit()
  Start-Sleep -Seconds 5
}
