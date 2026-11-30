# Undoes setup-account.ps1: removes the Omniboy account, its Windows
# profile and the Omniboy folder made for it. Saves are copied to your
# Desktop first. With -KeepAccount the account stays and only goes back
# to a normal desktop.

param(
    [string]$Name = 'Omniboy',
    [string]$Folder = "$env:SystemDrive\Omniboy",
    [switch]$KeepAccount,
    [switch]$Yes
)

$ErrorActionPreference = 'Stop'
$Quiet = [bool]$Yes
. "$PSScriptRoot\common.ps1"

if (-not (Test-Admin)) {
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"",
        '-Name', "`"$Name`"", '-Folder', "`"$Folder`"")
    if ($KeepAccount) { $arguments += '-KeepAccount' }
    Start-Process powershell.exe -Verb RunAs -ArgumentList $arguments
    exit
}

try {
    $user = Get-LocalUser -Name $Name -ErrorAction SilentlyContinue
    if (-not $user) { Stop-Here "There is no account named `"$Name`". Nothing was changed." }
    if ($user.Description -ne $Marker) {
        Stop-Here "The account `"$Name`" was not made by the Omniboy setup, so it is left alone."
    }
    $sid = $user.SID.Value

    if ($KeepAccount) {
        Confirm-Step "Give the account `"$Name`" its normal desktop back?"
        Clear-AccountShell $sid
        Write-Host "Done. `"$Name`" starts in a normal desktop from its next sign-in."
        if (-not $Quiet) { [void](Read-Host 'Press Enter to close') }
        exit 0
    }

    if (Test-Path "Registry::HKEY_USERS\$sid") {
        Stop-Here "The account `"$Name`" is signed in. Sign it out first, then run this again."
    }
    Write-Host "This removes the account `"$Name`", everything in its Windows profile,"
    Write-Host "and the folder $Folder. Saves are copied to your Desktop first."
    Write-Host "Games you put in $Folder\games are deleted with the folder; your"
    Write-Host 'originals elsewhere are not touched.'
    Confirm-Step 'Remove it all?'

    $ours = (Test-Path "$Folder\omniboy.exe")
    if ($ours -and (Test-Path "$Folder\omniboy-data")) {
        $keep = Join-Path ([Environment]::GetFolderPath('Desktop')) ('Omniboy saves ' + (Get-Date -Format 'yyyy-MM-dd HHmmss'))
        Copy-Item "$Folder\omniboy-data" $keep -Recurse
        Write-Host "Saves copied to $keep."
    }

    Get-CimInstance Win32_UserProfile | Where-Object { $_.SID -eq $sid } | Remove-CimInstance
    Remove-LocalUser -Name $Name
    Write-Host "Account `"$Name`" removed."

    if ($ours) {
        Set-Location $env:SystemRoot
        Remove-Item $Folder -Recurse -Force
        Write-Host "$Folder removed."
    }
    elseif (Test-Path $Folder) {
        Write-Host "$Folder does not look like an Omniboy folder, so it was left alone."
    }
    if (-not $Quiet) { [void](Read-Host 'Press Enter to close') }
}
catch {
    Stop-Here "Stopped: $($_.Exception.Message)"
}
