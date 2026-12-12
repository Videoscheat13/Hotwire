# Hotwire

Hotwire is a launcher for [LARP](https://github.com/larpcity/larp). It keeps LARP up to date for your graphics card, starts the game with your settings, and fixes the common problems with one click.

![Hotwire](docs/screenshot.png)

## Get started

1. Download **Hotwire.exe** from the [latest release](https://github.com/Videoscheat13/Hotwire/releases/latest).
2. Put it in any folder and run it. There is nothing to install, and it's one file.
3. Pick your Larp folder (Hotwire finds an existing one by itself), or let Hotwire install LARP there.
4. Under **Game**, pick the folder that holds `game_scarlett_master.exe`.
5. Press **Play**.

### "Windows protected your PC"

Hotwire isn't code-signed, so the first time you run it Windows SmartScreen may show this warning. Click **More info**, then **Run anyway**. Windows remembers it after that.

The exe is built from the code in this repository. Every release lists the file's SHA-256, so you can check your download with:

```powershell
Get-FileHash .\Hotwire.exe
```

## What it does

- **Updates LARP**: checks on startup and every 6 hours (you can turn this off), downloads the build for your card (NVIDIA, AMD, or the newest test build), checks its SHA-256 and installs it. Your saves, settings, shader cache and mods are kept.
- **Backs up first**: the files an update replaces are saved, and **Restore previous version** puts them back.
- **Updates itself**: Hotwire checks for a newer Hotwire too, and can install it by itself.
- **Starts the game** as Xbox Series X or S, with the frame rate and intro video setting you pick.
- **Shows what's there**: game folder, LARP version, DLSS/FSR files and GPU driver. Click the DLSS/FSR row to see each DLL and add a missing one.
- **Tools** (in Settings):
  - **NVIDIA shader heap fix**: run once, and again after a driver update.
  - **Clear shader cache**: for broken graphics or crashes after a driver or LARP update.
  - **Repair LARP files**: downloads the release again and puts back only the files that are broken or missing.
  - **Reset LARP settings**: puts the F10 menu back to default; your old settings are backed up first.
  - **Copy bug report**: versions, GPU, DLLs and the end of the log, ready to paste into a GitHub issue. Your Windows user name is left out.

Hotwire keeps its settings, downloads and backups in `%LOCALAPPDATA%\Hotwire`, so only `Hotwire.exe` sits in its folder. To remove Hotwire, delete the exe and that folder.

## Problems

[Open an issue](https://github.com/Videoscheat13/Hotwire/issues) and paste the bug report from **Settings → Tools → Copy bug report**. For problems with the game itself, use [LARP's issues](https://github.com/larpcity/larp/issues).

## Build

Needs Rust (rustup, `x86_64-pc-windows-gnu`) and MinGW-w64:

```powershell
winget install --id BrechtSanders.WinLibs.POSIX.UCRT -e
```
```powershell
.\build.ps1
```

`build.ps1` puts MinGW on the PATH, builds the release into `dist\Hotwire.exe` (and copies it to `-Out <path>` if given). `build.rs` gives the exe its icon and version with MinGW's `windres`. Tests: `cargo test --release` (with MinGW on the PATH). `Hotwire.exe --selftest` writes the release lookup, GPU and the Larp folders it finds to `selftest.txt`.

Written in Rust with [egui](https://github.com/emilk/egui). HTTPS uses Windows' own TLS (native-tls / SChannel), so nothing is compiled in C.
