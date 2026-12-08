# Hotwire

Hotwire is an auto-updating launcher for [LARP](https://github.com/larpcity/larp), written in Rust with [egui](https://github.com/emilk/egui).

- Checks the LARP releases on startup and every 6 hours, downloads the build for your card (NVIDIA, AMD, or the newest AMD test build), checks its SHA-256, and installs it into your Larp folder.
- Keeps `cache\`, `data\`, `logs\`, `mods\`, `game-dir.txt` and the `.ini` files. Files an update replaces are backed up to `%LOCALAPPDATA%\Hotwire\backup`, and **Restore previous version** puts them back.
- Finds an existing Larp folder on first start and identifies its version from the `larp.exe` SHA-256 in the release notes.
- Starts the game through the package's own `bin\launch.ps1`, as Xbox Series X or S, with the frame rate (`options.ini`) and the intro video setting you choose.
- System panel: game folder, LARP version, DLSS/FSR files (click the row to see each DLL and add a missing one), GPU and driver. Release notes of the newest build.
- Tools: NVIDIA shader heap fix, clear shader cache, repair LARP files (puts back only missing or damaged files), reset LARP settings (F10, backed up first), copy bug report.
- Just one file: Hotwire keeps its settings, downloads and backups in `%LOCALAPPDATA%\Hotwire`, so only `Hotwire.exe` sits in its folder.

## Build

Needs Rust (rustup, `x86_64-pc-windows-gnu`) and MinGW-w64:

```powershell
winget install --id BrechtSanders.WinLibs.POSIX.UCRT -e
```
```powershell
.\build.ps1
```

`build.ps1` puts MinGW on the PATH, builds the release into `dist\Hotwire.exe` (and copies it to `-Out <path>` if given). `build.rs` gives the exe its icon and version with MinGW's `windres`. Tests: `cargo test --release` (with MinGW on the PATH). `Hotwire.exe --selftest` writes the release lookup, GPU and the Larp folders it finds to `selftest.txt`.

HTTPS uses Windows' own TLS (native-tls / SChannel), so nothing is compiled in C.
