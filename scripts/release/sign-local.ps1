[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)][string]$Tag,
  [string]$Repo = "yeahhren/overture",
  [string]$Thumbprint = $env:OVERTURE_SIGN_THUMBPRINT,
  [string]$TimestampUrl = "http://ts.ssl.com",
  [switch]$NoPublish
)

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$version = $Tag.TrimStart("v")

function Find-SignTool {
  $hit = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1
  if (-not $hit) { throw "x64 signtool.exe not found; install the Windows SDK" }
  $hit.FullName
}

function Find-Cert {
  if ($Thumbprint) { return $Thumbprint.Replace(" ", "").ToUpper() }
  $certs = @(Get-ChildItem Cert:\CurrentUser\My | Where-Object { $_.EnhancedKeyUsageList.ObjectId -contains "1.3.6.1.5.5.7.3.3" -and $_.NotAfter -gt (Get-Date) })
  if ($certs.Count -eq 0) { throw "no valid code signing certificate found; insert the hardware token" }
  if ($certs.Count -gt 1) { throw "several code signing certificates found; pass -Thumbprint" }
  $certs[0].Thumbprint
}

$signtool = Find-SignTool
$sha1 = Find-Cert

function Sign-File([string]$path) {
  & $signtool sign /sha1 $sha1 /tr $TimestampUrl /td SHA256 /fd SHA256 /d "Overture" $path
  if ($LASTEXITCODE -ne 0) { throw "signing failed for $path" }
  & $signtool verify /pa $path
  if ($LASTEXITCODE -ne 0) { throw "verification failed for $path" }
}

$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $iscc) { $iscc = @("C:\Program Files (x86)\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1 }
if (-not $iscc) { throw "Inno Setup not found; run: winget install JRSoftware.InnoSetup" }

$work = Join-Path ([System.IO.Path]::GetTempPath()) "overture-sign-$([guid]::NewGuid())"
$assets = Join-Path $work "assets"
New-Item -ItemType Directory -Force -Path $assets | Out-Null

try {
  gh release download $Tag --repo $Repo --dir $assets
  if ($LASTEXITCODE -ne 0) { throw "cannot download release $Tag" }

  $targets = @("x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc")
  foreach ($target in $targets) {
    $archive = Join-Path $assets "overture-$target.tar.gz"
    if (-not (Test-Path $archive)) { throw "missing $archive" }
    $stage = Join-Path $work $target
    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    tar -xzf $archive -C $stage
    $top = Get-ChildItem $stage -Directory | Select-Object -First 1
    Sign-File (Join-Path $top.FullName "overture.exe")
    Remove-Item $archive
    tar -czf $archive -C $stage $top.Name

    $setup = Join-Path $assets "overture-$target-setup.exe"
    if (Test-Path $setup) { Remove-Item $setup }
    & $iscc "/DVersion=$version" "/DTarget=$target" "/DSource=$($top.FullName)" "/DOutDir=$assets" (Join-Path $root "scripts\installers\overture.iss") | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "installer build failed for $target" }
    Sign-File $setup
  }

  $sums = Get-ChildItem $assets -File | Where-Object { $_.Name -ne "SHA256SUMS" } | Sort-Object Name | ForEach-Object {
    "$((Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLower())  $($_.Name)"
  }
  [System.IO.File]::WriteAllText((Join-Path $assets "SHA256SUMS"), (($sums -join "`n") + "`n"))

  gh release upload $Tag --repo $Repo --clobber (Get-ChildItem $assets -File | ForEach-Object { $_.FullName })
  if ($LASTEXITCODE -ne 0) { throw "upload failed" }

  if (-not $NoPublish) {
    gh release edit $Tag --repo $Repo --draft=false --latest
    if ($LASTEXITCODE -ne 0) { throw "publish failed" }
    Write-Host "published $Tag"
  } else {
    Write-Host "uploaded signed assets to draft $Tag"
  }
} finally {
  Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
