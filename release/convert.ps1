# Turns your own copy of Fallout: New Vegas or Fallout 3 (Windows) into the files the handheld port needs.
# Your game folder is only read. Needs about 25 GB free; takes 35 minutes or so on a fast PC.
#   convert.ps1 [-Game "C:\path\to\Fallout New Vegas"] [-Cooked folder] [-Out folder]
#   -Game takes the game's folder (New Vegas or Fallout 3: told apart by its plugins), or nv / fo3
#   to look for that game in the usual places (no -Game: New Vegas first, then Fallout 3).
#   -SkipCook: redo only the textures and copying, from the cooked folder of an earlier run
param([string]$Game, [string]$Cooked = "$PSScriptRoot\cooked", [string]$Out = "$PSScriptRoot\gamedata", [switch]$SkipCook)
$ErrorActionPreference = "Stop"
$tools = "$PSScriptRoot\tools"

# Which game: from -Game (nv, fo3 or a folder), else from game.txt in the cooked folder once it is made.
function Get-GameKind([string]$g, [string]$cooked) {
    if ($g -match '^(nv|newvegas)$') { return "nv" }
    if ($g -match '^(fo3|fallout3)$') { return "fo3" }
    if ($g) {
        foreach ($d in @("$g\Data", $g)) {
            if (Test-Path "$d\Fallout3.esm") { return "fo3" }
            if (Test-Path "$d\FalloutNV.esm") { return "nv" }
        }
    }
    if ($cooked -and (Test-Path "$cooked\game.txt") -and ((Get-Content "$cooked\game.txt" -Raw) -match 'game=fo3')) { return "fo3" }
    return "nv"
}
$names = @{ nv = @("Fallout New Vegas", "newvegas"); fo3 = @("Fallout 3", "fallout3") }

if ($SkipCook -and -not (Test-Path "$Cooked\textures\textures.idx")) {
    throw "-SkipCook needs the cooked folder from an earlier run here: $Cooked (or give -Cooked `"C:\path\to\cooked`"). Without it, run Convert my game.bat on its own."
}
if (-not $SkipCook) {
    Write-Host "1/3  Converting the game (you can close this and run it again: it carries on)" -ForegroundColor Cyan
    $a = @("--out", "`"$Cooked`"", "--no-copy")
    if ($Game -match '^(nv|newvegas|fo3|fallout3)$') { $a = @("--game", (Get-GameKind $Game $null)) + $a }
    elseif ($Game) { $a = @("--game", "`"$Game`"") + $a }
    # no input: the converter waits for a key at the end otherwise
    $empty = New-TemporaryFile
    $p = Start-Process "$tools\nvv-cooker.exe" -ArgumentList $a -WorkingDirectory $tools -NoNewWindow -Wait -PassThru -RedirectStandardInput $empty
    if ($p.ExitCode -ne 0 -or -not (Test-Path "$Cooked\textures\textures.idx")) {
        throw "The converter stopped early. If it did not find the game, run: convert.ps1 -Game `"C:\path\to\$($names[(Get-GameKind $Game $null)][0])`""
    }
}

Write-Host "2/3  Making the textures fit the handheld's graphics chip" -ForegroundColor Cyan
New-Item -ItemType Directory -Force $Out | Out-Null
& "$tools\etcconv.exe" $Cooked --out $Out
if ($LASTEXITCODE -ne 0) { throw "The texture converter failed" }

Write-Host "3/3  Copying the rest" -ForegroundColor Cyan
# /XC /XN /XO: never over the converted textures
robocopy $Cooked $Out /E /XC /XN /XO /XD "$Cooked\_work" /XF cook-log.txt /NFL /NDL /NJH /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw "Copying failed (robocopy $LASTEXITCODE)" }
New-Item -ItemType Directory -Force "$Out\ui" | Out-Null
Copy-Item "$tools\pipboy.txt" "$Out\ui\pipboy.txt" -Force

$port = $names[(Get-GameKind $Game $Cooked)][1]
Write-Host "`nDone. On the card, DELETE the old ports/$port/gamedata folder first, then copy this one in:" -ForegroundColor Green
Write-Host "  $Out"
Write-Host "Copy gamedata, not cooked: most handhelds can't draw cooked's textures."
exit 0
