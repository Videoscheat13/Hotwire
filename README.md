# Hotwire

Hotwire is a launcher for [LARP](https://github.com/larpcity/larp) and [VODKA](https://github.com/skuza-oss/vodka). It keeps your layer up to date for your graphics card, starts the game with your settings, and fixes the common problems with one click.

![Hotwire](docs/screenshot.png)

## Get started

1. Download **Hotwire.exe** from the [latest release](https://github.com/Videoscheat13/Hotwire/releases/latest).
2. Put it in any folder and run it. There is nothing to install, and it's one file.
3. Pick your Larp folder (Hotwire finds an existing one by itself), or let Hotwire install LARP there. Want VODKA instead? See below.
4. Under **Game**, pick the folder that holds `game_scarlett_master.exe`.
5. Press **Play**.

### "Windows protected your PC"

Hotwire isn't code-signed, so the first time you run it Windows SmartScreen may show this warning. Click **More info**, then **Run anyway**. Windows remembers it after that.

The exe is built from the code in this repository. Every release lists the file's SHA-256, so you can check your download with:

```powershell
Get-FileHash .\Hotwire.exe
```

### LARP or VODKA

VODKA is skuza's fork of LARP, for NVIDIA RTX cards only. In **Settings → Layer**, pick LARP or VODKA. Each keeps its own folder, saves and settings, so you can switch back and forth. Hotwire installs, updates and starts the one you pick, and everything below works for both.

For VODKA, Hotwire also downloads the runtimes VODKA needs (Direct3D 12 Agility SDK, SDL3, DLSS, FSR, XeSS, Streamline and the MFG Unlocker) from their official sources, and checks each file's SHA-256 before it is used. Click the **Runtimes** row to see them. The first time you press Play, Windows may ask for admin permission once, so VODKA can set its NVIDIA driver profile.

## What it does

- **Updates LARP or VODKA**: checks on startup and every 6 hours (you can turn this off), downloads the build for your card (for LARP: NVIDIA, AMD, or the newest test build), checks its SHA-256 and installs it. Your saves, settings, shader cache and mods are kept.
- **Backs up first**: the files an update replaces are saved, and **Restore previous version** puts them back.
- **Updates itself**: Hotwire checks for a newer Hotwire too, and can install it by itself.
- **Starts the game** as Xbox Series X or S, with the frame rate and intro video setting you pick.
- **Shows what's there**: game folder, version, DLSS/FSR files (or VODKA's runtimes) and GPU driver. Click that row to see each file and add a missing one.
- **Tools** (in Settings):
  - **NVIDIA shader heap fix**: run once, and again after a driver update.
  - **Clear shader cache**: for broken graphics or crashes after a driver or layer update.
  - **Repair files**: downloads the release again and puts back only the files that are broken or missing. For VODKA it checks the runtimes too.
  - **Reset settings**: puts the F10 menu back to default; your old settings are backed up first.
  - **Copy bug report**: versions, GPU, DLLs and the end of the log, ready to paste into a GitHub issue. Your Windows user name is left out.

Hotwire keeps its settings, downloads and backups in `%LOCALAPPDATA%\Hotwire`, so only `Hotwire.exe` sits in its folder. To remove Hotwire, delete the exe and that folder.

## Problems

[Open an issue](https://github.com/Videoscheat13/Hotwire/issues) and paste the bug report from **Settings → Tools → Copy bug report**. For problems with the game itself, use [LARP's issues](https://github.com/larpcity/larp/issues) or [VODKA's issues](https://github.com/skuza-oss/vodka/issues).

## Build

Needs Rust (rustup, `x86_64-pc-windows-gnu`) and MinGW-w64:

```powershell
winget install --id BrechtSanders.WinLibs.POSIX.UCRT -e
```
```powershell
.\build.ps1
```

`build.ps1` puts MinGW on the PATH, builds the release into `dist\Hotwire.exe` (and copies it to `-Out <path>` if given). `build.rs` gives the exe its icon and version with MinGW's `windres`. Tests: `cargo test --release` (with MinGW on the PATH). `Hotwire.exe --selftest` writes the release lookup (LARP and VODKA), GPU and the folders it finds to `selftest.txt`.

Written in Rust with [egui](https://github.com/emilk/egui). HTTPS uses Windows' own TLS (native-tls / SChannel), so nothing is compiled in C.
