$ErrorActionPreference = "Stop"
$repo = if ($env:OVERTURE_REPO) { $env:OVERTURE_REPO } else { "yeahhren/overture" }
$channel = if ($env:OVERTURE_CHANNEL) { $env:OVERTURE_CHANNEL } else { "pre" }
$dest = if ($env:OVERTURE_HOME) { $env:OVERTURE_HOME } else { Join-Path $env:USERPROFILE ".overture" }
$arch = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq "Arm64") { "aarch64" } else { "x86_64" }
$target = "$arch-pc-windows-msvc"
$headers = @{ "User-Agent" = "overture-installer" }
if ($env:GITHUB_TOKEN) { $headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)" }
$api = "https://api.github.com/repos/$repo/releases"
if ($env:OVERTURE_VERSION) {
  $release = Invoke-RestMethod -Headers $headers "$api/tags/v$($env:OVERTURE_VERSION.TrimStart('v'))"
} elseif ($channel -eq "stable") {
  $release = Invoke-RestMethod -Headers $headers "$api/latest"
} else {
  $release = (Invoke-RestMethod -Headers $headers "$api?per_page=1")[0]
}
$name = "overture-$target.tar.gz"
$asset = $release.assets | Where-Object { $_.name -eq $name } | Select-Object -First 1
$sums = $release.assets | Where-Object { $_.name -eq "SHA256SUMS" } | Select-Object -First 1
if (-not $asset) { throw "no build for $target in $($release.tag_name)" }
if (-not $sums) { throw "release has no SHA256SUMS" }
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ([System.Guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
  $archive = Join-Path $tmp $name
  Invoke-WebRequest -Headers $headers -Uri $asset.browser_download_url -OutFile $archive
  $sumText = (Invoke-WebRequest -Headers $headers -Uri $sums.browser_download_url).Content
  $want = ($sumText -split "`n" | Where-Object { $_ -match [regex]::Escape($name) + "\s*$" } | Select-Object -First 1).Split(" ")[0].ToLower()
  $got = (Get-FileHash -Algorithm SHA256 $archive).Hash.ToLower()
  if ($want -ne $got) { throw "checksum mismatch" }
  $bin = Join-Path $dest "bin"
  New-Item -ItemType Directory -Force -Path $bin | Out-Null
  tar -xzf $archive -C $bin --strip-components=1
  $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
  if (($userPath -split ";") -notcontains $bin) {
    [Environment]::SetEnvironmentVariable("Path", "$userPath;$bin", "User")
    Write-Host "added $bin to your PATH; restart your terminal"
  }
  Write-Host "installed $($release.tag_name) to $bin"
} finally {
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
