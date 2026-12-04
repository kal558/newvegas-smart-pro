# Turns your own copy of Fallout: New Vegas (Windows) into the files the Smart Pro port needs.
# Your game folder is only read. Needs about 25 GB free; takes 35 minutes or so on a fast PC.
#   convert.ps1 [-Game "C:\path\to\Fallout New Vegas"] [-Cooked folder] [-Port folder]
param([string]$Game, [string]$Cooked = "$PSScriptRoot\cooked", [string]$Port = "$PSScriptRoot\port", [switch]$SkipCook)
$ErrorActionPreference = "Stop"
$tools = "$PSScriptRoot\tools"
$data = "$Port\newvegas\data\cooked"

if (-not $SkipCook) {
    Write-Host "1/3  Converting the game (you can close this and run it again: it carries on)" -ForegroundColor Cyan
    $a = @("--out", "`"$Cooked`"", "--no-copy")
    if ($Game) { $a = @("--game", "`"$Game`"") + $a }
    # no input: the converter waits for a key at the end otherwise
    $empty = New-TemporaryFile
    $p = Start-Process "$tools\nvv-cooker.exe" -ArgumentList $a -WorkingDirectory $tools -NoNewWindow -Wait -PassThru -RedirectStandardInput $empty
    if ($p.ExitCode -ne 0 -or -not (Test-Path "$Cooked\textures\textures.idx")) {
        throw "The converter stopped early. If it did not find the game, run: convert.ps1 -Game `"C:\path\to\Fallout New Vegas`""
    }
}

Write-Host "2/3  Making the textures fit the Smart Pro's graphics chip" -ForegroundColor Cyan
New-Item -ItemType Directory -Force $data | Out-Null
& "$tools\etcconv.exe" $Cooked --out $data
if ($LASTEXITCODE -ne 0) { throw "The texture converter failed" }

Write-Host "3/3  Copying the rest" -ForegroundColor Cyan
# /XC /XN /XO: never over the converted textures
robocopy $Cooked $data /E /XC /XN /XO /XD "$Cooked\_work" /XF cook-log.txt /NFL /NDL /NJH /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw "Copying failed (robocopy $LASTEXITCODE)" }
Copy-Item "$Port\newvegas\pipboy.txt" "$data\ui\pipboy.txt" -Force

Write-Host "`nDone. Copy everything inside this folder to roms\ports on the Smart Pro's card:" -ForegroundColor Green
Write-Host "  $Port"
exit 0
