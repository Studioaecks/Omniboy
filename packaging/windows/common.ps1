# Shared by setup-account.ps1 and remove-account.ps1.

$Marker = 'Omniboy game account'
$ShellKey = 'Software\Microsoft\Windows NT\CurrentVersion\Winlogon'

function Test-Admin {
    $me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    return $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Stop-Here([string]$Message) {
    Write-Host ''
    Write-Host $Message
    if (-not $script:Quiet) { [void](Read-Host 'Press Enter to close') }
    exit 1
}

function Confirm-Step([string]$Question) {
    if ($script:Quiet) { return }
    $answer = Read-Host "$Question Type YES to go on"
    if ($answer -ne 'YES') { Stop-Here 'Nothing was changed.' }
}

function Get-ProfilePath([string]$Sid) {
    $key = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$Sid"
    if (Test-Path $key) { return (Get-ItemProperty $key).ProfileImagePath }
    return $null
}

# Runs $Action with the name of the place under HKEY_USERS where the
# account's own settings are. They are opened from the account's settings
# file when the account is not signed in.
function Use-AccountSettings([string]$Sid, [scriptblock]$Action) {
    if (Test-Path "Registry::HKEY_USERS\$Sid") {
        & $Action $Sid
        return
    }
    $path = Get-ProfilePath $Sid
    if (-not $path -or -not (Test-Path "$path\NTUSER.DAT")) {
        throw 'The account has no settings file yet.'
    }
    $mount = 'OmniboySetup'
    & reg.exe load "HKU\$mount" "$path\NTUSER.DAT" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The settings file of the account could not be opened.' }
    try {
        & $Action $mount
    }
    finally {
        [GC]::Collect()
        [GC]::WaitForPendingFinalizers()
        & reg.exe unload "HKU\$mount" | Out-Null
    }
}

function Set-AccountShell([string]$Sid, [string]$Command) {
    Use-AccountSettings $Sid {
        param($root)
        $key = [Microsoft.Win32.Registry]::Users.CreateSubKey("$root\$ShellKey")
        try { $key.SetValue('Shell', $Command, [Microsoft.Win32.RegistryValueKind]::String) }
        finally { $key.Close() }
    }
}

function Clear-AccountShell([string]$Sid) {
    Use-AccountSettings $Sid {
        param($root)
        $key = [Microsoft.Win32.Registry]::Users.OpenSubKey("$root\$ShellKey", $true)
        if ($key) {
            try { $key.DeleteValue('Shell', $false) }
            finally { $key.Close() }
        }
    }
}

function Get-AccountShell([string]$Sid) {
    $script:found = $null
    Use-AccountSettings $Sid {
        param($root)
        $key = [Microsoft.Win32.Registry]::Users.OpenSubKey("$root\$ShellKey")
        if ($key) {
            try { $script:found = $key.GetValue('Shell') }
            finally { $key.Close() }
        }
    }
    return $script:found
}
