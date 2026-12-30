<#
.SYNOPSIS
Builds a test MSI into a temporary directory and validates its MSI 5.0 Single Package Authoring schema, all 13 UI
dialogs, size budget (<= 25 MB), and administrative unpack payload SHA-256 integrity.

.EXAMPLE
powershell -ExecutionPolicy Bypass -File platforms/windows/test-msi.ps1
#>
[CmdletBinding()]
param(
    [string] $Exe,
    [string] $CliExe,
    [string] $OutDir = (Join-Path ([IO.Path]::GetTempPath()) "ecclesia-timeplanner-msi-test-$PID"),
    [string] $CrtDir,
    [switch] $KeepTemp
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Resolve-Path (Join-Path $PSScriptRoot '../..')
$buildScript = Join-Path $PSScriptRoot 'build-msi.ps1'
$extractDir = Join-Path $OutDir 'admin-extract'

function ConvertTo-Plain([object[]] $arguments) {
    , [object[]] @(for ($i = 0; $i -lt $arguments.Count; $i++) {
            $value = $arguments[$i]
            if ($value -is [psobject]) { $value.psobject.BaseObject } else { $value }
        })
}
function Invoke-Com($object, [string] $member, [object[]] $arguments = @()) {
    $object.GetType().InvokeMember($member, 'InvokeMethod', $null, $object, (ConvertTo-Plain $arguments))
}
function Get-ComProperty($object, [string] $member, [object[]] $arguments = @()) {
    $object.GetType().InvokeMember($member, 'GetProperty', $null, $object, (ConvertTo-Plain $arguments))
}

$failures = New-Object System.Collections.Generic.List[string]
function Assert-True([bool] $condition, [string] $message) {
    if (-not $condition) { $failures.Add($message) }
}

Push-Location $root
try {
    if (-not $Exe -or -not $CliExe) {
        $meta = cargo metadata --no-deps --format-version 1 | ConvertFrom-Json
        $relDir = Join-Path $meta.target_directory 'release'
        if (-not $Exe) { $Exe = Join-Path $relDir 'ecclesia-time-planner.exe' }
        if (-not $CliExe) { $CliExe = Join-Path $relDir 'ecclesia-time.exe' }
    }
    $exeFull = (Resolve-Path $Exe).Path
    $cliFull = (Resolve-Path $CliExe).Path
}
finally { Pop-Location }

New-Item -ItemType Directory -Force $OutDir | Out-Null
try {
    $buildArgs = @{ Release = 0; Exe = $exeFull; CliExe = $cliFull; OutDir = $OutDir }
    if ($CrtDir) { $buildArgs.CrtDir = $CrtDir }

    Write-Host "Building test MSI in $OutDir ..."
    $built = & $buildScript @buildArgs
    $msiPath = ($built | Select-Object -Last 1).FullName
    if (-not $msiPath -or -not (Test-Path $msiPath)) { throw "build-msi.ps1 did not produce an MSI file" }
    $msiItem = Get-Item $msiPath
    $sizeMb = [math]::Round($msiItem.Length / 1MB, 2)
    Write-Host "Built: $($msiItem.Name) ($sizeMb MB)"

    # 1. Standard release naming (`win-x64`) and size budget (<= 25 MB)
    Assert-True ($msiItem.Name -match '^EcclesiaTimePlanner-v\d{2}-\d{2}-\d{2}\.0-v\d+\.\d+\.\d+-win-x64\.msi$') "MSI name violates win-x64 release naming convention: $($msiItem.Name)"
    Assert-True ($msiItem.Length -le (25 * 1MB)) "MSI size $sizeMb MB exceeds 25 MB budget"

    # 2. Open MSI read-only and validate every table and cross-reference
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $db = Invoke-Com $installer 'OpenDatabase' @($msiPath, 0)
    try {
        function Read-Table([string] $table, [string[]] $cols) {
            $colSql = ($cols | ForEach-Object { "``$_``" }) -join ', '
            $view = Invoke-Com $db 'OpenView' @("SELECT $colSql FROM ``$table``")
            [void] (Invoke-Com $view 'Execute')
            $rows = New-Object System.Collections.Generic.List[hashtable]
            while ($true) {
                $rec = Invoke-Com $view 'Fetch'
                if ($null -eq $rec) { break }
                $row = @{}
                for ($i = 0; $i -lt $cols.Count; $i++) {
                    $row[$cols[$i]] = Get-ComProperty $rec 'StringData' @(($i + 1))
                }
                $rows.Add($row)
            }
            [void] (Invoke-Com $view 'Close')
            return $rows
        }

        $summary = Get-ComProperty $db 'SummaryInformation' @(0)
        $pageCount = [int](Get-ComProperty $summary 'Property' @(14))
        $wordCount = [int](Get-ComProperty $summary 'Property' @(15))
        $template = [string](Get-ComProperty $summary 'Property' @(7))
        [void] [Runtime.InteropServices.Marshal]::ReleaseComObject($summary)
        Assert-True ($pageCount -eq 500) "Expected MSI 5.0 Page Count 500, got $pageCount"
        Assert-True ($wordCount -eq 2) "Expected Word Count Summary 2, got $wordCount"
        Assert-True ($template -eq 'x64;1033') "Expected Template 'x64;1033', got '$template'"

        $props = @{}
        foreach ($r in (Read-Table 'Property' @('Property', 'Value'))) { $props[$r.Property] = $r.Value }
        Assert-True ($props['ALLUSERS'] -eq '2') "Expected ALLUSERS=2"
        Assert-True ($props['MSIINSTALLPERUSER'] -eq '1') "Expected MSIINSTALLPERUSER=1"
        Assert-True ($props['REGISTERFILETYPES'] -eq '1') "Expected REGISTERFILETYPES=1"
        Assert-True (-not $props.ContainsKey('AUTOCHECKUPDATES')) "Expected AUTOCHECKUPDATES unset (off by default)"
        Assert-True ($props['ARPPRODUCTICON'] -eq 'AppIcon.ico') "Expected ARPPRODUCTICON=AppIcon.ico"
        Assert-True ($props['ErrorDialog'] -eq 'ErrorDialog') "Expected ErrorDialog='ErrorDialog'"

        $regRows = Read-Table 'Registry' @('Registry', 'Root', 'Key', 'Name', 'Value', 'Component_')
        foreach ($r in $regRows) {
            Assert-True ([int]$r.Root -eq -1) "Registry '$($r.Registry)' Root must be -1 for dual-scope"
        }
        $autoUpdateReg = $regRows | Where-Object { $_.Registry -eq 'AutoCheckUpdatesPref' } | Select-Object -First 1
        Assert-True ($null -ne $autoUpdateReg -and $autoUpdateReg.Name -eq 'AutoCheckUpdates') "Missing AutoCheckUpdatesPref registry row"
        $shortcutProps = Read-Table 'MsiShortcutProperty' @('MsiShortcutProperty', 'Shortcut_', 'PropertyKey', 'PropVariantValue')
        $startMenuAumid = $shortcutProps | Where-Object { $_.Shortcut_ -eq 'StartMenu' -and $_.PropertyKey -eq 'System.AppUserModel.ID' } | Select-Object -First 1
        Assert-True ($null -ne $startMenuAumid -and $startMenuAumid.PropVariantValue -eq 'org.ecclesiasoftlabs.timeplanner') "Missing StartMenu System.AppUserModel.ID"

        $filesTbl = @{}
        foreach ($r in (Read-Table 'File' @('File', 'Component_', 'FileName', 'FileSize'))) { $filesTbl[$r.File] = $r }
        Assert-True ($filesTbl.Count -eq 5) "Expected 5 files in File table, got $($filesTbl.Count)"

        $dialogs = @{}
        foreach ($r in (Read-Table 'Dialog' @('Dialog', 'Attributes', 'Control_First', 'Control_Default', 'Control_Cancel'))) {
            $dialogs[$r.Dialog] = $r
        }
        foreach ($d in @('PrepareDialog', 'WelcomeDialog', 'ScopeDialog', 'FolderDialog', 'BrowseDialog', 'VerifyReadyDialog', 'MaintenanceDialog', 'ProgressDialog', 'ExitDialog', 'CancelDialog', 'UserExitDialog', 'FatalErrorDialog', 'ErrorDialog')) {
            Assert-True ($dialogs.ContainsKey($d)) "Required dialog '$d' missing"
        }

        function Read-BinaryBytes([string] $binName) {
            $v = Invoke-Com $db 'OpenView' @("SELECT ``Data`` FROM ``Binary`` WHERE ``Name`` = '$binName'")
            [void] (Invoke-Com $v 'Execute')
            $rec = Invoke-Com $v 'Fetch'
            $sz = [int](Get-ComProperty $rec 'DataSize' @(1))
            $rawStr = Invoke-Com $rec 'ReadStream' @(1, $sz, 2)
            $bytes = [Text.Encoding]::Default.GetBytes($rawStr)
            [void] (Invoke-Com $v 'Close')
            return $bytes
        }
        foreach ($bn in @{ BannerSide = @(165, 351); TopBanner = @(496, 59) }.GetEnumerator()) {
            $bmp = Read-BinaryBytes $bn.Key
            $bmOk = ($bmp.Length -ge 54 -and $bmp[0] -eq 0x42 -and $bmp[1] -eq 0x4D)
            $bw = if ($bmOk) { [BitConverter]::ToInt32($bmp, 18) } else { 0 }
            $bh = if ($bmOk) { [BitConverter]::ToInt32($bmp, 22) } else { 0 }
            $bbpp = if ($bmOk) { [BitConverter]::ToUInt16($bmp, 28) } else { 0 }
            Assert-True ($bmOk -and $bw -eq $bn.Value[0] -and $bh -eq $bn.Value[1] -and $bbpp -eq 24) "Binary '$($bn.Key)' must be $($bn.Value[0])x$($bn.Value[1]) 24-bit BMP"
        }

        $customActions = @{}
        foreach ($r in (Read-Table 'CustomAction' @('Action', 'Type'))) { $customActions[$r.Action] = [int]$r.Type }
        Assert-True ($customActions['StopRunningApp'] -eq 98) "StopRunningApp must be Type 98"
        Assert-True ($customActions['LaunchApp'] -eq 226) "LaunchApp must be Type 226"
        Assert-True ($customActions['AdoptExistingUserDir'] -eq 51) "AdoptExistingUserDir must be Type 51"
        Assert-True ($customActions['AdoptExistingMachineDir'] -eq 51) "AdoptExistingMachineDir must be Type 51"
        Assert-True ($customActions['DetectScopeMachine'] -eq 51) "DetectScopeMachine must be Type 51"

        $appSearches = @{}
        foreach ($r in (Read-Table 'AppSearch' @('Property', 'Signature_'))) { $appSearches[$r.Property] = $r.Signature_ }
        Assert-True ($appSearches['EXISTINGUSERDIR'] -eq 'RegUserInstallDir') "AppSearch missing EXISTINGUSERDIR -> RegUserInstallDir"
        Assert-True ($appSearches['EXISTINGMACHINEDIR'] -eq 'RegMachineInstallDir') "AppSearch missing EXISTINGMACHINEDIR -> RegMachineInstallDir"

        $regLocators = @{}
        foreach ($r in (Read-Table 'RegLocator' @('Signature_', 'Root', 'Key', 'Name', 'Type'))) { $regLocators[$r.Signature_] = $r }
        Assert-True ($regLocators.ContainsKey('RegUserInstallDir') -and [int]$regLocators['RegUserInstallDir'].Root -eq 1 -and [int]$regLocators['RegUserInstallDir'].Type -eq 18) "RegUserInstallDir must read 64-bit HKCU raw InstallDir"
        Assert-True ($regLocators.ContainsKey('RegMachineInstallDir') -and [int]$regLocators['RegMachineInstallDir'].Root -eq 2 -and [int]$regLocators['RegMachineInstallDir'].Type -eq 18) "RegMachineInstallDir must read 64-bit HKLM raw InstallDir"

        $controls = Read-Table 'Control' @('Dialog_', 'Control', 'Type', 'Text')
        $scopeGroupBox = $controls | Where-Object { $_.Dialog_ -eq 'ScopeDialog' -and $_.Control -eq 'ExistingGroup' -and $_.Type -eq 'GroupBox' } | Select-Object -First 1
        Assert-True ($null -ne $scopeGroupBox) "ScopeDialog missing ExistingGroup GroupBox"
        foreach ($c in $controls) {
            if ($c.Type -eq 'PushButton' -and $c.Control -eq 'Back') {
                Assert-True ($c.Text -eq ('{\NavBtnFont}' + ([char]0x276E) + '  &Back')) "PushButton '$($c.Dialog_).Back' should use 10pt heavy left chevron label, got '$($c.Text)'"
            } elseif ($c.Type -eq 'PushButton' -and $c.Control -eq 'Next') {
                Assert-True ($c.Text -eq ('{\NavBtnFont}&Next  ' + ([char]0x276F))) "PushButton '$($c.Dialog_).Next' should use 10pt heavy right chevron label, got '$($c.Text)'"
            }
        }

        Write-Host "MSI table & schema validation complete ($($dialogs.Count) dialogs, $($filesTbl.Count) files)."
    }
    finally {
        [void] [Runtime.InteropServices.Marshal]::ReleaseComObject($db)
        [void] [Runtime.InteropServices.Marshal]::ReleaseComObject($installer)
        [GC]::Collect()
        [GC]::WaitForPendingFinalizers()
    }

    # 3. Administrative unpack test (msiexec /a) + SHA-256 verification of all 5 payload files
    New-Item -ItemType Directory -Force $extractDir | Out-Null
    $logPath = Join-Path $OutDir 'admin-extract.log'
    Write-Host "Running msiexec /a unpack test into $extractDir ..."
    $proc = Start-Process -FilePath 'msiexec.exe' -ArgumentList @('/a', "`"$msiPath`"", '/qn', "TARGETDIR=`"$extractDir`"", '/l*v', "`"$logPath`"") -Wait -PassThru
    Assert-True ($proc.ExitCode -eq 0) "msiexec /a exited with code $($proc.ExitCode) (see $logPath)"

    if (-not $CrtDir) {
        $CrtDir = Get-ChildItem -Directory -ErrorAction SilentlyContinue -Path @(
            "${env:ProgramFiles}\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\Microsoft.VC14*.CRT",
            "${env:ProgramFiles(x86)}\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64\Microsoft.VC14*.CRT"
        ) | Sort-Object FullName | Select-Object -Last 1 -ExpandProperty FullName
    }
    $expectedSources = @{
        'ecclesia-time-planner.exe' = $exeFull
        'ecclesia-time.exe'         = $cliFull
        'msvcp140.dll'              = (Join-Path $CrtDir 'msvcp140.dll')
        'vcruntime140.dll'          = (Join-Path $CrtDir 'vcruntime140.dll')
        'vcruntime140_1.dll'        = (Join-Path $CrtDir 'vcruntime140_1.dll')
    }
    function Get-Sha256Hex([string]$FilePath) {
        $sha = [System.Security.Cryptography.SHA256]::Create()
        $stream = [System.IO.File]::OpenRead($FilePath)
        try {
            $bytes = $sha.ComputeHash($stream)
            return ([System.BitConverter]::ToString($bytes) -replace '-', '')
        }
        finally {
            $stream.Dispose()
            $sha.Dispose()
        }
    }

    $extractedFiles = Get-ChildItem -Path $extractDir -Recurse -File
    foreach ($name in $expectedSources.Keys) {
        $match = $extractedFiles | Where-Object { $_.Name -ieq $name } | Select-Object -First 1
        Assert-True ($null -ne $match) "Unpacked payload missing '$name'"
        if ($null -ne $match) {
            $srcHash = Get-Sha256Hex $expectedSources[$name]
            $dstHash = Get-Sha256Hex $match.FullName
            Assert-True ($srcHash -eq $dstHash) "SHA-256 mismatch for '$name'"
        }
    }

    # 4. Rebuilding into the same directory preserves the previous MSI untouched and increments .N monotonically
    $builtSecond = & $buildScript @buildArgs
    $msiPathSecond = ($builtSecond | Select-Object -Last 1).FullName
    Assert-True (Test-Path $msiPath) "Previous MSI was deleted or moved when building a new one"
    Assert-True ($null -ne $msiPathSecond -and (Test-Path $msiPathSecond)) "Second build did not create a new MSI"
    Assert-True ($msiPathSecond -ne $msiPath) "Second build overwrote the previous MSI instead of bumping the release number"
    if ($msiPathSecond) {
        $secondName = Split-Path -Leaf $msiPathSecond
        Assert-True ($secondName -match '^EcclesiaTimePlanner-v\d{2}-\d{2}-\d{2}\.1-v\d+\.\d+\.\d+-win-x64\.msi$') "Expected second build to bump release number to .1-v...-win-x64.msi, got '$secondName'"
    }

    if ($failures.Count -gt 0) {
        Write-Host "`nFAILED ($($failures.Count) issues):" -ForegroundColor Red
        foreach ($f in $failures) { Write-Host "  - $f" -ForegroundColor Red }
        exit 1
    }

    Write-Host "`nALL CHECKS PASSED: $($msiItem.Name) ($sizeMb MB <= 25 MB), all 13 dialogs & dual-scope tables valid, msiexec /a exit 0 with all 5 payload files byte-identical." -ForegroundColor Green
}
finally {
    if (-not $KeepTemp) {
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $OutDir
    }
}
