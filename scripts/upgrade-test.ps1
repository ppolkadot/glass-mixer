<#
.SYNOPSIS
  Installs the published setup and the candidate setup over each other, under the real
  Glass Mixer identity, on a disposable GitHub-hosted Windows runner.

.DESCRIPTION
  release.yml runs this between building the packages and creating the draft. It uses the
  exact files: the published setup, pinned below by SHA-256, and the candidate's setup and
  executable, checked against the build manifest.

    1. Install the published version with a desktop shortcut and launch at login.
    2. Block launch at login as Task Manager does, then upgrade to the candidate.
    3. Go back to the published version.
    4. Turn launch at login off as the app does, then upgrade to the candidate again.
    5. Turn launch at login on as the app does, then uninstall.

  Every step checks the installed executable's SHA-256, the versions Windows displays, the
  installed files, the shortcuts, launch at login and a synthetic settings file.

  Glass Mixer is never opened: every setup is silent, which skips "Start Glass Mixer".
  Setup itself runs "glass-mixer.exe --exit", which returns before any audio or settings
  code, and the app's log must show nothing but those calls.

  IT CHANGES THE REAL INSTALLATION OF WHOEVER RUNS IT, so it refuses to run outside a
  GitHub-hosted Windows Server runner, or where any trace of Glass Mixer already exists.
  To test an installer on your own PC, use installer-smoke.ps1.
#>
param(
    # The downloaded build artifact, with dist\ and target\release\ inside.
    [Parameter(Mandatory)][string]$Candidate,
    # SHA-256 of dist\build-manifest.json, as the build job reported it.
    [Parameter(Mandatory)][string]$ManifestSha256,
    # A new folder for the setup logs, the app's log and the results.
    [Parameter(Mandatory)][string]$Evidence
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

# The published version to upgrade from. Both hashes are in that release's build-manifest.json.
$old = @{
    Version   = '0.8.0'
    Url       = 'https://github.com/ppolkadot/glass-mixer/releases/download/v0.8.0/glass-mixer-0.8.0-setup.exe'
    SetupHash = 'b7a46c1edadc3b7be8a65d77b745ad8c231aa363fb0d593bf379c6ac4311d52c'
    ExeHash   = '93305ea7a4b5a503fd5d3180c506ccb59d1e4b384cc0a781349df2edc8d65c4d'
}

# The real identity, as installer\glass-mixer.iss and the app write it.
$appId = 'B6C1A2E4-6F5D-4C1B-9B7E-3A1D2F7C9E10'
$appName = 'Glass Mixer'
$valueName = 'GlassMixer'
$installDir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\Glass Mixer'
$settingsDir = Join-Path $env:APPDATA 'GlassMixer'
$logDir = Join-Path $env:LOCALAPPDATA 'GlassMixer'
$exe = Join-Path $installDir 'glass-mixer.exe'
$links = @('Programs', 'DesktopDirectory') | ForEach-Object { Join-Path ([Environment]::GetFolderPath($_, 'DoNotVerify')) "$appName.lnk" }
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$approvedKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$uninstallKeys = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'

function Get-Sha256([string]$path) { (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() }
function Get-Value([string]$key) { (Get-ItemProperty -LiteralPath $key -Name $valueName -ErrorAction SilentlyContinue).$valueName }
function Get-UninstallEntries { @(Get-ChildItem $uninstallKeys -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -like "*$appId*" }) }
function Get-AppProcesses { @(Get-Process glass-mixer -ErrorAction SilentlyContinue) }

# Refuse before changing anything.
$refusals = @()
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted') { $refusals += 'this is not a GitHub-hosted runner' }
if ((Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\ProductOptions').ProductType -eq 'WinNT') { $refusals += 'this is a desktop edition of Windows, not Windows Server' }
if (Get-AppProcesses) { $refusals += 'Glass Mixer is running' }
if (Get-UninstallEntries) { $refusals += 'Glass Mixer is installed' }
foreach ($key in $runKey, $approvedKey) { if ($null -ne (Get-Value $key)) { $refusals += "a startup value exists in $key" } }
foreach ($path in @($installDir, $settingsDir, $logDir) + $links) { if (Test-Path -LiteralPath $path) { $refusals += "$path exists" } }
if ($refusals) { throw "Refusing to run, nothing was changed: $($refusals -join '; ')." }

$Evidence = (New-Item -ItemType Directory -Path $Evidence).FullName
$results = New-Object System.Collections.Generic.List[string]
$failures = 0
function Write-Result([string]$line) { $results.Add($line); Write-Host $line }
function Check([string]$name, [bool]$ok, [string]$detail = '') {
    if (-not $ok) { $script:failures++ }
    Write-Result ('  {0}  {1}{2}' -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $name, $(if ($detail) { " ($detail)" }))
}
function Assert-Hash([string]$path, [string]$expected) {
    $actual = Get-Sha256 $path
    if ($actual -cne $expected) { throw "$path has SHA-256 $actual, expected $expected. It was not used." }
}

# The candidate is what the build job described, and what the draft would contain.
$manifestPath = Join-Path $Candidate 'dist\build-manifest.json'
Assert-Hash $manifestPath $ManifestSha256.ToLowerInvariant()
$manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
if ($manifest.commit -cne $env:GITHUB_SHA -or $manifest.run_id -cne $env:GITHUB_RUN_ID) { throw 'The manifest describes another commit or run.' }
if ($manifest.version -eq $old.Version) { throw "The candidate is also $($old.Version). Pin the previous release at the top of this script." }
$setupName = "glass-mixer-$($manifest.version)-setup.exe"
$new = @{
    Version   = $manifest.version
    Setup     = (Resolve-Path -LiteralPath (Join-Path $Candidate "dist\$setupName")).Path
    SetupHash = $manifest.sha256.$setupName
    ExeHash   = $manifest.sha256.'glass-mixer.exe'
}
Assert-Hash $new.Setup $new.SetupHash
Assert-Hash (Join-Path $Candidate 'target\release\glass-mixer.exe') $new.ExeHash

$download = New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))
$old.Setup = Join-Path $download.FullName "glass-mixer-$($old.Version)-setup.exe"
for ($attempt = 1; ; $attempt++) {
    try { Invoke-WebRequest -Uri $old.Url -OutFile $old.Setup -UseBasicParsing -TimeoutSec 120; break }
    catch { if ($attempt -eq 3) { throw }; Start-Sleep -Seconds (5 * $attempt) }
}
Assert-Hash $old.Setup $old.SetupHash
foreach ($package in $old, $new) { Write-Result "$($package.Version): setup $($package.SetupHash), executable $($package.ExeHash)" }

# What must be true after the next setup. The steps below change the startup values as the user would.
$runCommand = "`"$exe`" --minimized"
$expected = @{ Run = $null; Approved = $null }
function Set-Startup([string]$run, [byte[]]$approved) {
    if ($run) { New-ItemProperty -LiteralPath $runKey -Name $valueName -PropertyType String -Value $run -Force | Out-Null }
    else { Remove-ItemProperty -LiteralPath $runKey -Name $valueName }
    if (-not (Test-Path -LiteralPath $approvedKey)) { New-Item -Path $approvedKey -Force | Out-Null }
    New-ItemProperty -LiteralPath $approvedKey -Name $valueName -PropertyType Binary -Value $approved -Force | Out-Null
    $expected.Run = $run
    $expected.Approved = $approved -join ','
}

function Invoke-Silently([string]$file, [string]$arguments, [string]$log) {
    $start = New-Object Diagnostics.ProcessStartInfo $file, "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART $arguments /LOG=`"$(Join-Path $Evidence $log)`""
    $start.UseShellExecute = $false
    $process = [Diagnostics.Process]::Start($start)
    if (-not $process.WaitForExit(180000)) {
        taskkill.exe /F /T /PID $process.Id | Out-Null
        throw "$file did not finish within 3 minutes."
    }
    $process.ExitCode
}

function Test-Settings {
    $files = @(Get-ChildItem -LiteralPath $settingsDir -Recurse -File)
    Check 'the settings are untouched' ($files.Count -eq 1 -and (Get-Sha256 $settingsFile) -ceq $settingsHash) "$($files.Name -join ', ')"
    Check 'Glass Mixer is not running' ((Get-AppProcesses).Count -eq 0)
}

function Install([string]$step, $package, [string]$log, [string]$arguments = '') {
    Write-Result $step
    Assert-Hash $package.Setup $package.SetupHash
    $code = Invoke-Silently $package.Setup $arguments $log
    Check 'setup exits with 0' ($code -eq 0) "exit $code"

    $hash = Get-Sha256 $exe
    Check "the installed executable is the exact $($package.Version) build" ($hash -ceq $package.ExeHash) $hash
    $info = (Get-Item -LiteralPath $exe).VersionInfo
    Check 'its properties show that version' ("$($info.FileVersion)".Trim() -eq $package.Version -and "$($info.ProductVersion)".Trim() -eq $package.Version) "$($info.FileVersion), $($info.ProductVersion)"
    $entries = Get-UninstallEntries
    $entry = $entries | Select-Object -First 1 | Get-ItemProperty
    Check 'Windows lists it once, for this user, with that version' ($entries.Count -eq 1 -and $entries[0].Name -like 'HKEY_CURRENT_USER\*' -and
        $entry.DisplayVersion -eq $package.Version -and $entry.DisplayName -eq "$appName version $($package.Version)") "$($entries.Count): $($entry.DisplayName)"
    $files = @(Get-ChildItem -LiteralPath $installDir -Recurse -File | ForEach-Object { $_.FullName.Substring($installDir.Length + 1) } | Sort-Object) -join ', '
    Check 'the folder has exactly the expected files' ($files -eq ($installedFiles -join ', ')) $files

    $targets = foreach ($link in $links) { if (Test-Path -LiteralPath $link) { $shell.CreateShortcut($link).TargetPath } else { "no $link" } }
    Check 'the Start menu and desktop shortcuts open it' (@($targets | Where-Object { $_ -eq $exe }).Count -eq 2) ($targets -join ', ')
    $run = Get-Value $runKey
    Check 'launch at login is as the user left it' ("$run" -eq "$($expected.Run)") $(if ($run) { $run } else { 'off' })
    $approved = (Get-Value $approvedKey) -join ','
    Check 'the Task Manager choice is as the user left it' ($approved -eq "$($expected.Approved)") $(if ($approved) { $approved } else { 'none' })
    Test-Settings
}

$shell = New-Object -ComObject WScript.Shell
$installedFiles = @('glass-mixer.exe', 'README.md', 'LICENSE.txt', 'THIRD-PARTY-NOTICES.txt', 'fonts\LICENSE.txt', 'fonts\GoogleSans-OFL.txt',
    'unins000.dat', 'unins000.exe') | Sort-Object
New-Item -ItemType Directory -Path $settingsDir | Out-Null
$settingsFile = Join-Path $settingsDir 'settings.json'
[IO.File]::WriteAllText($settingsFile, '{"version":4,"theme":"light","synthetic":"upgrade-test"}')
$settingsHash = Get-Sha256 $settingsFile

try {
    $expected.Run = $runCommand
    Install "1. Install $($old.Version)" $old '1-install.log' '/TASKS="desktopicon,autostart"'

    Set-Startup $runCommand (3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8)
    Install "2. Upgrade to $($new.Version), launch at login blocked in Task Manager" $new '2-upgrade.log'
    Install "3. Roll back to $($old.Version)" $old '3-rollback.log'

    Set-Startup '' (3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8)
    Install "4. Upgrade to $($new.Version), launch at login turned off" $new '4-upgrade.log'

    Set-Startup $runCommand (2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0)
    Write-Result "5. Uninstall $($new.Version), launch at login turned on"
    $uninstaller = (Get-UninstallEntries | Select-Object -First 1 | Get-ItemProperty).UninstallString.Trim('"')
    $code = Invoke-Silently $uninstaller '' '5-uninstall.log'
    # A temporary copy of the uninstaller does the work and closes the log last.
    $log = Join-Path $Evidence '5-uninstall.log'
    for ($wait = 0; $wait -lt 150 -and (Get-Content -LiteralPath $log -Tail 1 -ErrorAction SilentlyContinue) -notlike '*Log closed.'; $wait++) { Start-Sleep -Milliseconds 200 }
    $done = Select-String -LiteralPath $log -SimpleMatch 'Uninstallation process succeeded.' -Quiet
    Check 'the uninstaller succeeds and exits with 0' ($done -and $code -eq 0) "exit $code"
    $left = @(@($installDir) + $links | Where-Object { Test-Path -LiteralPath $_ })
    Check 'the folder and both shortcuts are gone' ($left.Count -eq 0) ($left -join ', ')
    Check 'Windows no longer lists it' ((Get-UninstallEntries).Count -eq 0)
    Check 'both startup values are gone' ($null -eq (Get-Value $runKey) -and $null -eq (Get-Value $approvedKey))
    Test-Settings
} catch {
    Check 'every step ran' $false $_.Exception.Message
}

# The app logs each start with its arguments, so its log shows whether it did anything else.
Write-Result "The app's log"
$appLog = Join-Path $logDir 'glass-mixer.log'
$lines = @(if (Test-Path -LiteralPath $appLog) { Copy-Item -LiteralPath $appLog -Destination $Evidence; Get-Content -LiteralPath $appLog })
$found = @($lines | ForEach-Object { $_ -replace '^.*?(Glass Mixer \S+ starting|--exit: )', '$1' }) -join ' | '
$wanted = @($old, $new, $old, $new | ForEach-Object { "Glass Mixer $($_.Version) starting (args: [`"--exit`"])"; '--exit: NotRunning' }) -join ' | '
Check 'the app only ran as "--exit", once for each replaced or removed copy' ($found -ceq $wanted) $found

$summary = if ($failures) { "$failures checks FAILED." } else { 'All checks passed.' }
Write-Result $summary
[IO.File]::WriteAllLines((Join-Path $Evidence 'results.txt'), $results)
if ($failures) { exit 1 }
exit 0
