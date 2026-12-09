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

function Publish-Url {
  & $tailscale funnel --bg --https=443 "http://127.0.0.1:$Port" *> $null
  $dns = ((& $tailscale status --json | ConvertFrom-Json).Self.DNSName).TrimEnd(".")
  if ($dns) {
    gh variable set SIGNING_URL --body "https://$dns" --repo $Repo *> $null
  }
}

Publish-Url

while ($true) {
  node (Join-Path $dir "signd.mjs") *>> $log
  Start-Sleep -Seconds 5
  Publish-Url
}
