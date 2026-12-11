param(
  [switch]$Canary,
  [string]$Version,
  [switch]$Yes,
  [switch]$NoModifyPath,
  [switch]$NoLinkerCheck
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$repo = if ($env:OVERTURE_REPO) { $env:OVERTURE_REPO } else { "yeahhren/overture" }
$channel = if ($Canary) { "canary" } elseif ($env:OVERTURE_CHANNEL) { $env:OVERTURE_CHANNEL } else { "stable" }
if ($channel -eq "pre") { $channel = "canary" }
if (-not $Version -and $env:OVERTURE_VERSION) { $Version = $env:OVERTURE_VERSION }
$dest = if ($env:OVERTURE_HOME) { $env:OVERTURE_HOME } else { Join-Path $env:USERPROFILE ".overture" }
$bin = Join-Path $dest "bin"
$arm = $env:PROCESSOR_ARCHITECTURE -eq "ARM64" -or $env:PROCESSOR_ARCHITEW6432 -eq "ARM64"
$arch = if ($arm) { "aarch64" } else { "x86_64" }
$target = "$arch-pc-windows-msvc"
$headers = @{ "User-Agent" = "overture-installer"; "Accept" = "application/vnd.github+json" }
if ($env:GITHUB_TOKEN) { $headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)" }
$api = "https://api.github.com/repos/$repo/releases"

function Say($text) { Write-Host $text }
function Step($sign, $color, $text) { Write-Host " $sign " -ForegroundColor $color -NoNewline; Write-Host $text }
function Fail($text) { Step "x" Red $text; throw $text }
function Ask($question, $default) {
  if ($Yes) { return $default }
  Write-Host " ? " -ForegroundColor Magenta -NoNewline
  $r = Read-Host $question
  if ([string]::IsNullOrWhiteSpace($r)) { return $default }
  return $r.Trim()
}

function Get-UserPath {
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $false)
  try { return [string]$key.GetValue("Path", "", [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } finally { $key.Close() }
}

function Set-UserPath($value) {
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
  try { $key.SetValue("Path", $value, [Microsoft.Win32.RegistryValueKind]::ExpandString) } finally { $key.Close() }
  if (-not ("Overture.Env" -as [type])) {
    Add-Type -Namespace Overture -Name Env -MemberDefinition @"
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
"@
  }
  $out = [UIntPtr]::Zero
  [void][Overture.Env]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, "Environment", 2, 5000, [ref]$out)
}

function Find-Linker {
  $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
  if (-not (Test-Path $vswhere)) { return $null }
  $component = if ($arm) { "Microsoft.VisualStudio.Component.VC.Tools.ARM64" } else { "Microsoft.VisualStudio.Component.VC.Tools.x86.x64" }
  $path = & $vswhere -latest -products * -requires $component -property installationPath 2>$null | Select-Object -First 1
  if ($path) { return $path }
  return $null
}

Say ""
Write-Host " over" -ForegroundColor Magenta -NoNewline; Write-Host "tu" -ForegroundColor Red -NoNewline; Write-Host "re" -ForegroundColor Cyan -NoNewline; Write-Host " installer" -ForegroundColor DarkGray
Say ""

$note = $null
if ($Version) {
  try { $release = Invoke-RestMethod -Headers $headers "${api}/tags/v$($Version.TrimStart('v'))" } catch { Fail "release v$($Version.TrimStart('v')) not found" }
} else {
  try { $all = Invoke-RestMethod -Headers $headers "${api}?per_page=30" } catch { Fail "cannot reach GitHub releases: $($_.Exception.Message)" }
  $list = @($all | Where-Object { -not $_.draft })
  if ($channel -eq "canary") {
    $release = $list | Where-Object { $_.prerelease } | Select-Object -First 1
    if (-not $release) { $release = $list | Select-Object -First 1 }
  } else {
    $release = $list | Where-Object { -not $_.prerelease } | Select-Object -First 1
    if (-not $release) {
      $release = $list | Select-Object -First 1
      $note = "no stable release yet, so installing the latest pre-release"
    }
  }
}
if (-not $release) { Fail "no releases found in $repo" }
$name = "overture-$target.tar.gz"
$asset = $release.assets | Where-Object { $_.name -eq $name } | Select-Object -First 1
$sums = $release.assets | Where-Object { $_.name -eq "SHA256SUMS" } | Select-Object -First 1
if (-not $asset) { Fail "no build for $target in $($release.tag_name)" }
if (-not $sums) { Fail "release $($release.tag_name) has no SHA256SUMS" }
$kind = if ($release.prerelease) { "pre-release" } else { "stable" }

$vs = $null
$linker = $null
if (-not $NoLinkerCheck) {
  $vs = Find-Linker
  $linker = if ($vs) { "found MSVC build tools in $vs" } else { "missing: MSVC build tools (link.exe)" }
}
$pathEntries = (Get-UserPath) -split ";" | Where-Object { $_ }
$onPath = $pathEntries -contains $bin

Step "i" Cyan "overture $($release.tag_name) ($kind, $channel channel) for $target"
if ($note) { Step "!" Yellow $note }
Say ""
Say "   install to   $bin"
if ($NoModifyPath) { Say "   PATH         unchanged (-NoModifyPath)" }
elseif ($onPath) { Say "   PATH         already contains $bin" }
else { Say "   PATH         add $bin to your user PATH" }
if ($linker) { Say "   linker       $linker" }
Say ""
Write-Host "   uninstall any time with: overture self uninstall" -ForegroundColor DarkGray
Say ""
$answer = Ask "proceed with installation? [Y/n]" "y"
if ($answer -notmatch "^(y|yes)$") { Step "-" DarkGray "cancelled"; return }
Say ""

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ([System.Guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
  Step ">" Magenta "downloading $name"
  $archive = Join-Path $tmp $name
  $plain = @{ "User-Agent" = "overture-installer" }
  Invoke-WebRequest -UseBasicParsing -Headers $plain -Uri $asset.browser_download_url -OutFile $archive
  $sumText = (Invoke-WebRequest -UseBasicParsing -Headers $plain -Uri $sums.browser_download_url).Content
  if ($sumText -is [byte[]]) { $sumText = [System.Text.Encoding]::UTF8.GetString($sumText) }
  $line = $sumText -split "`n" | Where-Object { $_ -match ([regex]::Escape($name) + "\s*$") } | Select-Object -First 1
  if (-not $line) { Fail "SHA256SUMS has no entry for $name" }
  $want = $line.Trim().Split(" ")[0].ToLower()
  $got = (Get-FileHash -Algorithm SHA256 $archive).Hash.ToLower()
  if ($want -ne $got) { Fail "checksum mismatch for $name" }
  Step "+" Green "checksum verified"

  $stage = Join-Path $tmp "x"
  New-Item -ItemType Directory -Path $stage | Out-Null
  tar -xzf $archive -C $stage --strip-components=1
  if ($LASTEXITCODE -ne 0) { Fail "could not extract $name" }
  New-Item -ItemType Directory -Force -Path $bin | Out-Null
  foreach ($f in Get-ChildItem $stage) {
    $target_path = Join-Path $bin $f.Name
    $old = "$target_path.old"
    Remove-Item -Force -Recurse $old -ErrorAction SilentlyContinue
    if (Test-Path $target_path) { Move-Item -Force $target_path $old }
    Move-Item -Force $f.FullName $target_path
    Remove-Item -Force -Recurse $old -ErrorAction SilentlyContinue
  }
  Set-Content -Path (Join-Path $dest "channel") -Value $channel -Encoding ascii
  Step "+" Green "installed overture $($release.tag_name) to $bin"

  if (-not $NoModifyPath -and -not $onPath) {
    $current = Get-UserPath
    $new = if ($current) { "$bin;$current" } else { $bin }
    Set-UserPath $new
    Set-Content -Path (Join-Path $dest "path-entry") -Value $bin -Encoding utf8
    $env:Path = "$bin;$env:Path"
    Step "+" Green "added $bin to your user PATH"
  }
} finally {
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

if (-not $NoLinkerCheck -and -not $vs) {
  Say ""
  Step "!" Yellow "overture build needs the MSVC linker (link.exe) from the Visual Studio Build Tools, and everything else works without it"
  $winget = Get-Command winget -ErrorAction SilentlyContinue
  if ($winget -and -not $Yes) {
    Say "   1) install the Build Tools with the C++ workload now (a few GB, asks for admin approval)"
    Say "   2) skip, I'll install them myself"
    $pick = Ask "choose [1/2]" "1"
    if ($pick -eq "1") {
      Step ">" Magenta "installing Visual Studio Build Tools through winget"
      & winget install --id Microsoft.VisualStudio.2022.BuildTools -e --source winget --accept-package-agreements --accept-source-agreements --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
      if (Find-Linker) { Step "+" Green "MSVC build tools installed" } else { Step "!" Yellow "the Build Tools install did not finish, rerun it from the Visual Studio Installer" }
    } else {
      Say "   get them from https://visualstudio.microsoft.com/visual-cpp-build-tools/ (workload: Desktop development with C++)"
    }
  } else {
    Say "   get them from https://visualstudio.microsoft.com/visual-cpp-build-tools/ (workload: Desktop development with C++)"
  }
}

Say ""
Step "+" Green "overture is installed"
Say "   open a new terminal, then run: overture --help"
Say ""
