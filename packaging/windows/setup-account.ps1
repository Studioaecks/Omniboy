# Makes a Windows account that signs in straight to the game.
#
# It adds one standard (not administrator) account, copies this Omniboy
# folder to a place that account can use, and sets that one account to
# start Omniboy in place of a desktop. No other account is changed.
# remove-account.ps1 undoes all of it.

param(
    [string]$Name = 'Omniboy',
    [string]$Folder = "$env:SystemDrive\Omniboy",
    # Answer every question with yes and make the account without a password.
    [switch]$Yes
)

$ErrorActionPreference = 'Stop'
$Quiet = [bool]$Yes
. "$PSScriptRoot\common.ps1"

if (-not (Test-Admin)) {
    # Ask Windows for administrator rights and start again.
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"",
        '-Name', "`"$Name`"", '-Folder', "`"$Folder`"")
    Start-Process powershell.exe -Verb RunAs -ArgumentList $arguments
    exit
}

try {
    $source = Split-Path $PSScriptRoot -Parent
    if (-not (Test-Path "$source\omniboy.exe")) {
        Stop-Here "omniboy.exe was not found in $source. Run this from the windows folder inside the Omniboy folder."
    }

    Write-Host 'Omniboy account setup'
    Write-Host ''
    Write-Host "This adds a Windows account named `"$Name`" that starts in the game."
    Write-Host "Omniboy is copied to $Folder for it. Your own account is not changed."
    Write-Host 'In the game, the PC in the bedroom leads to the sign-in screen,'
    Write-Host 'where you sign in to your own account.'
    Write-Host ''

    $existing = Get-LocalUser -Name $Name -ErrorAction SilentlyContinue
    if ($existing -and $existing.Description -ne $Marker) {
        Stop-Here "An account named `"$Name`" already exists and was not made by this setup. Nothing was changed. Choose another name with -Name."
    }
    Confirm-Step 'Set this up now?'

    if (-not $existing) {
        if ($Quiet) {
            $password = New-Object Security.SecureString
        }
        else {
            $password = Read-Host 'Password for the new account (just press Enter for none)' -AsSecureString
        }
        if ($password.Length -eq 0) {
            $existing = New-LocalUser -Name $Name -NoPassword -Description $Marker -AccountNeverExpires
        }
        else {
            $existing = New-LocalUser -Name $Name -Password $password -PasswordNeverExpires `
                -Description $Marker -AccountNeverExpires
        }
        # S-1-5-32-545 is the ordinary Users group, whatever its name is in
        # this language of Windows.
        Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $Name -ErrorAction SilentlyContinue
        Write-Host "Account `"$Name`" added."
    }
    else {
        Write-Host "Account `"$Name`" is already there and is used again."
    }
    $sid = $existing.SID.Value

    $sameFolder = (Resolve-Path $source).Path.TrimEnd('\') -ieq $Folder.TrimEnd('\')
    if (-not $sameFolder) {
        # Saves made in your own account stay where they are.
        & robocopy.exe $source $Folder /E /XD omniboy-data /NFL /NDL /NJH /NJS /NP | Out-Null
        if ($LASTEXITCODE -ge 8) { throw "Copying Omniboy to $Folder failed." }
        Write-Host "Omniboy copied to $Folder."
    }
    New-Item -ItemType Directory -Force -Path "$Folder\games" | Out-Null
    & icacls.exe $Folder /grant "*${sid}:(OI)(CI)M" /T /Q | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "The account could not be given the use of $Folder." }

    # The account's settings file normally appears at its first sign-in.
    # Windows can make it now.
    if (-not (Get-ProfilePath $sid)) {
        Add-Type -Namespace Omniboy -Name Native -MemberDefinition @'
[DllImport("userenv.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern int CreateProfile(string sid, string name, System.Text.StringBuilder path, uint size);
'@
        $made = New-Object System.Text.StringBuilder 260
        $result = [Omniboy.Native]::CreateProfile($sid, $Name, $made, 260)
        if ($result -ne 0) { throw ('Windows could not prepare the account (code 0x{0:X8}).' -f $result) }
    }

    Set-AccountShell $sid "`"$Folder\omniboy.exe`""

    Write-Host ''
    Write-Host 'Done.'
    Write-Host "1. Put the games you dumped from your own cartridges in $Folder\games."
    Write-Host "2. Sign out, then pick `"$Name`" on the sign-in screen."
    Write-Host ''
    Write-Host 'To get a normal desktop back in that account, hold Ctrl and Shift'
    Write-Host 'and press Delete inside Omniboy. To remove the account and the'
    Write-Host "folder, run remove-account in $Folder\windows from your own account."
    if (-not $Quiet) { [void](Read-Host 'Press Enter to close') }
}
catch {
    Stop-Here "Setup stopped: $($_.Exception.Message)"
}
