# Builds Brain.exe and brainctl.exe into this folder, and a zip of them for a release.
# Quit Brain first: a running program cannot be replaced.
Set-Location $PSScriptRoot
# Without this, the program would carry the name of the Windows user who built it.
$flags = "['--remap-path-prefix=$env:USERPROFILE=~', '--remap-path-prefix=$PSScriptRoot=brain']"
cargo build --release --bins --config "target.'cfg(windows)'.rustflags=$flags"
if ($LASTEXITCODE -ne 0) { exit 1 }
Copy-Item target\release\brain.exe Brain.exe -Force -ErrorAction Stop
Copy-Item target\release\brainctl.exe brainctl.exe -Force -ErrorAction Stop
Compress-Archive Brain.exe, brainctl.exe, README.md, LICENSE Brain-windows-x64.zip -Force -ErrorAction Stop
