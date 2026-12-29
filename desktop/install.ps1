# Installe Cloud Brain sur ce PC : raccourcis Bureau et menu Démarrer.
# Le programme doit déjà être compilé dans bin\ (voir README.md).
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "bin\CloudBrain.exe"
Write-Host "`n  Installation de Cloud Brain...`n" -ForegroundColor Green
if (-not (Test-Path $exe)) { Write-Host "  bin\CloudBrain.exe est introuvable : compile-le d'abord (voir README.md)." -ForegroundColor Red; Read-Host "Entrée pour quitter"; exit 1 }

# L'ancienne version (Python) ne démarre plus avec Windows : la nouvelle prend sa place.
$run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
if (Get-ItemProperty -Path $run -Name "CloudBrain" -ErrorAction SilentlyContinue) {
  Remove-ItemProperty -Path $run -Name "CloudBrain"
  New-ItemProperty -Path $run -Name "Cloud Brain" -Value "`"$exe`" --tray" -PropertyType String -Force | Out-Null
  Write-Host "> Démarrage avec Windows : passé à la nouvelle version"
}

Write-Host "> Raccourcis"
$shell = New-Object -ComObject WScript.Shell
foreach ($dir in @([Environment]::GetFolderPath("Desktop"), "$env:APPDATA\Microsoft\Windows\Start Menu\Programs")) {
  $lnk = $shell.CreateShortcut((Join-Path $dir "Cloud Brain.lnk"))
  $lnk.TargetPath = $exe
  $lnk.Arguments = ""
  $lnk.WorkingDirectory = $root
  $lnk.IconLocation = "$exe,0"
  $lnk.Description = "Ton second cerveau vidéo"
  $lnk.Save()
}

Write-Host "`n  C'est prêt ! Lance « Cloud Brain » depuis le Bureau ou le menu Démarrer." -ForegroundColor Green
Write-Host "  Au premier lancement, Windows demande si Cloud Brain peut utiliser le réseau :"
Write-Host "  accepte pour les réseaux privés, c'est ce qui permet à ton téléphone de lui envoyer des vidéos.`n"
