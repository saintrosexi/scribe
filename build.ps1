# Проверяет, собирает и кладёт установщик в dist\SCRIBE-Setup.exe
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
cargo test
if ($LASTEXITCODE) { throw 'Тесты не прошли' }
# в готовом файле не должно быть путей этого компьютера
$env:RUSTFLAGS = "-Ctarget-feature=+crt-static --remap-path-prefix=$env:USERPROFILE=~ --remap-path-prefix=$PSScriptRoot=."
cargo build --release
if ($LASTEXITCODE) { throw 'Сборка не удалась' }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\release\scribe.exe dist\SCRIBE-Setup.exe -Force
Get-Item dist\SCRIBE-Setup.exe
