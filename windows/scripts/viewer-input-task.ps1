param([Parameter(Mandatory = $true)][string]$Script, [string]$Exe = "$env:USERPROFILE\Code\sill-windows-viewer\target\release\sill-windows.exe")
$ErrorActionPreference = "Stop"
if (-not (Test-Path -LiteralPath $Exe)) { throw "Build the viewer first: $Exe" }
if (Test-Path -LiteralPath $Script) {
    $scriptPath = (Resolve-Path -LiteralPath $Script).Path
    $null = Get-Content -Raw -LiteralPath $scriptPath | ConvertFrom-Json
} else {
    $null = $Script | ConvertFrom-Json
    $scriptPath = Join-Path $env:TEMP "PalmdeskViewer-input.json"
    [System.IO.File]::WriteAllText($scriptPath, $Script, (New-Object System.Text.UTF8Encoding($false)))
}
$action = "`"$Exe`" viewer drive --script `"$scriptPath`""
# /it defaults to the current account. Avoid alternate-account password prompts.
$runAs = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
# Windows PowerShell's native argument marshalling strips unescaped inner quotes.
$taskAction = $action.Replace('"', '\"')
& schtasks.exe /create /tn PalmdeskViewerInput /tr $taskAction /it /sc once /sd 01/01/2000 /st 00:00 /f
if ($LASTEXITCODE) { throw "Could not create PalmdeskViewerInput ($LASTEXITCODE)" }
Write-Host "Updated PalmdeskViewerInput: interactive user $runAs; one-time start 2000-01-01 00:00 (past)."
Write-Host "Action: $action"
Write-Host "Input JSON: $scriptPath"
& schtasks.exe /run /tn PalmdeskViewerInput
if ($LASTEXITCODE) { throw "Could not run PalmdeskViewerInput ($LASTEXITCODE)" }
Write-Host "Requested SendInput driver in the logged-on desktop session."
