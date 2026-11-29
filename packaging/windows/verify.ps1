param(
    [Parameter(Mandatory)][string] $Candidate,
    [Parameter(Mandatory)][string] $CandidateBin,
    [Parameter(Mandatory)][string] $BaselineTag,
    [Parameter(Mandatory)][string] $Evidence
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = (Resolve-Path -LiteralPath "$PSScriptRoot\..\..").Path
$definition = "$PSScriptRoot\Fliuno.wxs"
$profile = Join-Path $Evidence 'profile'
$baseline = Join-Path $Evidence 'baseline'
$defaultDir = Join-Path $env:ProgramFiles 'Fliuno'
$customDir = Join-Path $Evidence 'Apps With Spaces\Fliuno'
$movedDir = Join-Path $Evidence 'Moved Fliuno'
$shortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Fliuno.lnk'
$registry = 'HKLM:\Software\AuronaLabs\Fliuno'
$version = (& "$CandidateBin\fliuno.exe" --version) -replace '^fliuno ', ''
$oldVersion = $BaselineTag.Substring(1)
$oldPackage = Join-Path $baseline "fliuno-$BaselineTag-windows-x64.msi"
$parsed = [version]$version
$futureVersion = '{0}.{1}.{2}' -f $parsed.Major, $parsed.Minor, ($parsed.Build + 1)
$futurePackage = Join-Path $Evidence 'future-fixture.msi'
$originalPath = $env:Path

function Get-MsiValue([string] $package, [string] $query) {
    $database = $installer.OpenDatabase($package, 0)
    $view = $database.OpenView($query)
    # COM returns an automation null; do not emit it alongside the value.
    $null = $view.Execute()
    $record = $view.Fetch()
    if ($null -eq $record) { throw "No MSI row matched $query" }
    $record.StringData(1)
}
function Invoke-Installer([string] $operation, [string] $package, [string] $step,
                          [string] $directory = '', [int] $expectedExit = 0) {
    $log = Join-Path $Evidence "$step.log"
    $arguments = "$operation `"$package`" /qn /norestart /l*v `"$log`""
    if ($directory) { $arguments += " INSTALLFOLDER=`"$directory`"" }
    $process = Start-Process -FilePath msiexec.exe -WindowStyle Hidden -Wait -PassThru -ArgumentList $arguments
    if ($process.ExitCode -ne $expectedExit) { throw "MSI $step exited $($process.ExitCode). See $log" }
}
function Test-Installation([string] $directory, [string] $expected, [string] $source,
                           [string] $productCode = '') {
    $machinePath = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $env:Path = "$machinePath;$originalPath"
    $command = Get-Command fliuno.exe -CommandType Application | Select-Object -First 1
    if ($command.Source -ne "$directory\fliuno.exe") { throw "Machine PATH resolves to $($command.Source)" }
    if ((& fliuno.exe --version) -ne "fliuno $expected") { throw 'Installed version differs' }
    foreach ($name in 'fliuno.exe', 'fliuno-app-server.exe') {
        if ((Get-FileHash "$directory\$name").Hash -ne (Get-FileHash "$source\$name").Hash) {
            throw "Installed $name differs from its build"
        }
    }
    if ($productCode) {
        if (!(Test-Path -LiteralPath $shortcut)) { throw 'Start Menu shortcut is missing' }
        $advertisement = $installer.ShortcutTarget($shortcut)
        $shortcutProduct = $advertisement.StringData(1)
        $componentPath = $installer.ComponentPath($shortcutProduct, $advertisement.StringData(3))
        if ($shortcutProduct -ne $productCode -or $componentPath -ne "$directory\fliuno.exe") {
            throw "Shortcut points to $shortcutProduct at $componentPath; expected $productCode at $directory\fliuno.exe"
        }
        $arp = "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$productCode"
        foreach ($record in @(
            (Get-ItemPropertyValue -LiteralPath $arp -Name InstallLocation)
            (Get-ItemPropertyValue -LiteralPath $registry -Name InstallDirectory)
        )) {
            if ($record.TrimEnd('\') -ne $directory.TrimEnd('\')) { throw "Unexpected registered location: $record" }
        }
    }
}
function Test-DirectoryRemoved([string] $directory) {
    foreach ($name in 'fliuno.exe', 'fliuno-app-server.exe') {
        if (Test-Path -LiteralPath "$directory\$name") { throw "$directory\$name is still installed" }
    }
    $paths = [Environment]::GetEnvironmentVariable('Path', 'Machine').Split(';')
    if ($paths.TrimEnd('\') -contains $directory.TrimEnd('\')) { throw "MSI PATH entry remains: $directory" }
}
function Test-Uninstallation([string] $directory, [string] $productCode) {
    Test-DirectoryRemoved $directory
    foreach ($path in $shortcut, "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$productCode") {
        if (Test-Path -LiteralPath $path) { throw "MSI integration is still installed: $path" }
    }
    if (Get-ItemPropertyValue -LiteralPath $registry -Name InstallDirectory -ErrorAction SilentlyContinue) {
        throw 'The MSI installation directory is still registered'
    }
    foreach ($file in '.fliuno/config.toml', '.fliuno/credentials/openai.key', '.fliuno/state/workbench.db') {
        if (!(Test-Path -LiteralPath "$profile\$file")) { throw "Profile file was removed: $file" }
    }
}

if ($parsed -le [version]$oldVersion) { throw 'Candidate must be newer than the baseline' }
if ((Get-Command fliuno.exe -CommandType Application -ErrorAction SilentlyContinue) -or
    (Test-Path -LiteralPath "$defaultDir\fliuno.exe") -or (Test-Path -LiteralPath $shortcut) -or
    (Get-ItemPropertyValue -LiteralPath $registry -Name InstallDirectory -ErrorAction SilentlyContinue)) { throw 'Run the lifecycle check on a fresh runner' }
New-Item -ItemType Directory -Path $Evidence -Force | Out-Null
$installer = New-Object -ComObject WindowsInstaller.Installer
$productCodeQuery = 'SELECT `Value` FROM `Property` WHERE `Property` = ''ProductCode'''
$product = Get-MsiValue $Candidate $productCodeQuery
$directoryProperty = Get-MsiValue $Candidate 'SELECT `Value` FROM `Property` WHERE `Property` = ''WIXUI_INSTALLDIR'''
$picker = Get-MsiValue $Candidate 'SELECT `Argument` FROM `ControlEvent` WHERE `Dialog_` = ''InstallDirDlg'' AND `Control_` = ''ChangeFolder'' AND `Event` = ''SpawnDialog'''
$arguments = Get-MsiValue $Candidate 'SELECT `Arguments` FROM `Shortcut` WHERE `Shortcut` = ''FliunoStartMenu'''
if ($directoryProperty -ne 'INSTALLFOLDER' -or $picker -ne 'BrowseDlg' -or $arguments -ne '--start-menu') {
    throw 'Installer folder picker or launcher configuration is missing'
}
python "$root\scripts\verify_installer_profile.py" download $BaselineTag windows $baseline
python "$root\scripts\verify_installer_profile.py" seed $profile "$baseline\fliuno-app-server.exe" $oldVersion
wix msi validate $Candidate
wix build -arch x64 -ext WixToolset.UI.wixext -d "FliunoVersion=$futureVersion" `
    -d "BinDir=$CandidateBin" -out $futurePackage $definition
$futureProduct = Get-MsiValue $futurePackage $productCodeQuery

Invoke-Installer '/i' $Candidate 'default-install'
Test-Installation $defaultDir $version $CandidateBin $product
Invoke-Installer '/x' $Candidate 'default-uninstall'
Test-Uninstallation $defaultDir $product

Invoke-Installer '/i' $oldPackage 'install-published-baseline'
Test-Installation $defaultDir $oldVersion $baseline
Invoke-Installer '/i' $Candidate 'upgrade-move-to-custom' $customDir
Test-DirectoryRemoved $defaultDir
Test-Installation $customDir $version $CandidateBin $product
python "$root\scripts\verify_installer_profile.py" verify $profile "$customDir\fliuno-app-server.exe" $version

Invoke-Installer '/i' $futurePackage 'upgrade-retain-custom'
Test-Installation $customDir $version $CandidateBin $futureProduct
Invoke-Installer '/i' $Candidate 'reject-downgrade' '' 1603
if (!(Select-String -LiteralPath "$Evidence\reject-downgrade.log" -SimpleMatch 'A newer version of Fliuno is already installed.' -Quiet)) {
    throw 'Downgrade failed for an unexpected reason'
}
Test-Installation $customDir $version $CandidateBin $futureProduct
Invoke-Installer '/x' $futurePackage 'custom-uninstall'
Test-Uninstallation $customDir $futureProduct

Invoke-Installer '/i' $Candidate 'custom-reinstall' $movedDir
Test-Installation $movedDir $version $CandidateBin $product
python "$root\scripts\verify_installer_profile.py" verify $profile "$movedDir\fliuno-app-server.exe" $version
Invoke-Installer '/x' $Candidate 'custom-reinstall-uninstall'
Test-Uninstallation $movedDir $product

# Leave the default candidate in place for the installed terminal tests.
Invoke-Installer '/i' $Candidate 'reinstall-for-terminal-tests'
Test-Installation $defaultDir $version $CandidateBin $product
python "$root\scripts\verify_installer_profile.py" verify $profile "$defaultDir\fliuno-app-server.exe" $version
