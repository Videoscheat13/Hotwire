# Hotwire

Hotwire is a launcher for [LARP](https://github.com/larpcity/larp) and the runners built on it or on VIctory: [Larp-AMD](https://github.com/iceboerg00/larp-amd), [VODKA](https://github.com/skuza-oss/vodka), [ReVIctory](https://github.com/ReTerryDavis/ReVIctory) and [VIctory Bogdy](https://github.com/ByBogdy/victory-bogdy). It keeps your runner up to date for your graphics card, starts the game with your settings, shows how far each runner has got, and fixes the common problems with one click.

![Hotwire](docs/screenshot.png)

## Get started

1. Download **Hotwire.exe** from the [latest release](https://github.com/Videoscheat13/Hotwire/releases/latest).
2. Put it in any folder and run it. There is nothing to install, and it's one file.
3. Pick your runner. The first time, Hotwire asks which one you want and suggests the best ones for your graphics card. It also shows the runners already on your PC, so you can keep using one of those. Nothing is downloaded before you pick, and you can add or switch runners later on the **Runners** page.
4. Under **Game**, pick the folder that holds `game_scarlett_master.exe`.
5. Press **Play**.

### "Windows protected your PC"

Hotwire isn't code-signed, so the first time you run it Windows SmartScreen may show this warning. Click **More info**, then **Run anyway**. Windows remembers it after that.

The exe is built from the code in this repository. Every release lists the file's SHA-256, so you can check your download with:

```powershell
Get-FileHash .\Hotwire.exe
```

### Runners

Open **Runners** in the sidebar and press **Install** on the one you want (or **Use** once it's installed). Hotwire suggests the best ones for your graphics card, and shows each one's version and Portwatch VI score. Each runner keeps its own folder, saves and settings, so you can switch back and forth.

| Runner | Cards | Hotwire starts it |
|---|---|---|
| LARP | NVIDIA, AMD (separate builds, plus test builds) | yes, with your Play as settings |
| Larp-AMD | AMD Radeon RX 6000 and newer, also NVIDIA and Intel | yes, with your Play as settings |
| VODKA | NVIDIA RTX only | yes, with your Play as settings |
| ReVIctory | AMD and NVIDIA | opens ReVIctory's own launcher |
| VIctory Bogdy | AMD Radeon RX 6000 and newer (NVIDIA experimental) | runs its PLAY.cmd with your game folder (needs PowerShell 7, which it offers to install) |

LARP, Larp-AMD, ReVIctory and VIctory Bogdy are no longer on GitHub: their Install is greyed out, and a copy you already have still plays. The Welcome page suggests the best runners for your graphics card from all the lists, with the rest under **More runners**.

**Not installed**, at the bottom of the Runners page, lists every other runner [Portwatch VI](https://portwatch-vi.xyz/) has in testing, plus the Windows builds on [PortRadar](https://portradar.net/) that are on GitHub (builds hosted elsewhere are left out). Hotwire hasn't checked these, so install only what you trust. **Install** downloads the newest Windows zip or exe from the runner's GitHub releases, checks it against GitHub's SHA-256, unpacks it into `HotwireLauncher\Runners\<name>` next to Hotwire, and **Play** starts its exe. **Use** makes it the runner Home, Release notes and Settings are about, like Hotwire's own: switch between all your installed runners that way. Its game folder, saves and graphics are set in the runner itself. An installed runner moves up among your runners; **Remove** takes any runner, Hotwire's own too, off the list again without deleting its files. All runners, Hotwire's own too, are installed into that one **Runners folder** (Settings → Runner & game lets you pick another); a runner you already have somewhere else gets a **Move to Runners folder** button, which moves its whole folder there (same drive only, nothing is copied). Runners that are new on the lists since you last looked get a **New** badge and come first. A search box finds a runner by name or repository, and coloured chips show which graphics cards (NVIDIA, AMD, Intel) each one is made for. **Port status** has Install, Use and Play buttons for these runners too. Hotwire doesn't run installers: runners that only come as a Setup.exe, or only for Linux, get a **Download page** button instead.

For VODKA, Hotwire also downloads the runtimes VODKA needs (Direct3D 12 Agility SDK, SDL3, DLSS, FSR, XeSS, Streamline and the MFG Unlocker) from their official sources, and checks each file's SHA-256 before it is used. Click the **Runtimes** row to see them. The first time you press Play, Windows may ask for admin permission once, so VODKA can set its NVIDIA driver profile.

### Start from Steam or a shortcut

```
Hotwire.exe --play vodka --console x --exit-on-close
```

starts that runner straight away and closes Hotwire when the game ends. The runners are `larp`, `larp-amd`, `vodka`, `revictory` and `bogdy`; `--console s` or `x` picks the console for that start only. The runner you picked in Hotwire stays as it is.

In Steam: **Games → Add a Non-Steam Game**, pick Hotwire.exe, and paste the options into its **Properties → Launch Options**. **Settings → Shortcut** copies the options for the runner you use, or puts a shortcut on your desktop. Runners you've installed from the lists work too, such as `--play suspect`.

## What it does

- **Updates your runner**: checks on startup and every 6 hours (you can turn this off), downloads the build for your card (for LARP: NVIDIA, AMD, or the newest test build), checks its SHA-256 and installs it. Your saves, settings, shader cache and mods are kept. Every runner can be set to its newest test build instead (Settings → Updates → Build, or **Get test builds** on the Release notes page when the newest release is one); back on stable, a newer test build you have is kept until the stable build catches up.
- **Backs up first**: the files an update replaces are saved, and **Restore previous version** puts them back.
- **Updates your Other runners too**: with the same setting, the Other runners you've installed are updated to their newest release (SHA-256 checked, your own files and chosen exe kept). One that is open is left until it's closed.
- **Updates itself**: Hotwire checks for a newer Hotwire too, and can install it by itself.
- **Versions of your Other runners**: **Versions** on a runner's card lists its GitHub releases. Install any of them and Hotwire stays on it, or follow the newest stable version or the newest test build.
- **Reads its runner list from this repository**: [`runners.json`](runners.json) can give Hotwire's own runners a new name, repository, description or graphics cards (`gpus`), retire one (`"retired": true` takes it off the lists to install; a copy you have keeps working), add runners to the Other runners list (`add`: `name`, `repo`, `gpus`) or take repositories off it (`remove`). Hotwire fetches it on startup and keeps the last copy, so a change here reaches everyone without a new Hotwire. How a runner is installed and started stays in Hotwire itself, so a new runner of that kind still needs a new version.
- **Starts the game** as Xbox Series X or S, with the frame rate and intro video setting you pick.
- **Shows what's there**: game folder, version, DLSS/FSR files (or VODKA's runtimes) and GPU driver. Click that row to see each file and add a missing one.
- **Release notes**: what changed in the last releases of your runner.
- **Port status**: how far each runner has got, from the player test reports on [Portwatch VI](https://portwatch-vi.xyz/): score, how far it gets, FPS and testers, with a link to each report.
- **Saves**: your runner's saves, and the saves of your other runners, ready to copy over. Save files that get replaced are backed up first.
- **Save copies**: Hotwire copies your runner's saves before each start and update (when something has changed) and keeps the 10 newest. **Go back to this** on the Saves page puts one back; the saves you had are copied first. For the runners Hotwire starts itself, not Other runners.
- **Play time**: Runners shows how long each runner has been open and when you last started it. It is only kept on your PC.
- **Mods**: the `.dll` and `.asi` mods in your runner's `mods` folder. Add one, or turn one off without deleting it.
- **Tools** (in Settings → Tools):
  - **NVIDIA shader heap fix**: run once, and again after a driver update.
  - **Clear shader cache**: for broken graphics or crashes after a driver or layer update.
  - **Repair files**: downloads the release again and puts back only the files that are broken or missing. For VODKA it checks the runtimes too.
  - **Reset settings**: puts the F10 menu back to default; your old settings are backed up first.
  - **Copy bug report**: versions, GPU, DLLs and the end of the log, ready to paste into a GitHub issue. Your Windows user name is left out.

Hotwire keeps its settings, downloads and backups in `%LOCALAPPDATA%\Hotwire`, so only `Hotwire.exe` sits in its folder. To remove Hotwire, delete the exe and that folder.

## Problems

[Open an issue](https://github.com/Videoscheat13/Hotwire/issues) and paste the bug report from **Settings → Tools → Copy bug report**. For problems with the game itself, use the issues of your runner: the **GitHub** button on the Runners page takes you there.

## Build

GitHub Actions ([`.github/workflows/build.yml`](.github/workflows/build.yml)) runs the tests and builds `Hotwire.exe` on every push to `main` and every pull request, and checks that the exe has its icon and version info; the exe is in each run's artifacts.

Releases are only started by hand. Raise `version` in `Cargo.toml` and push it to `main`, then either run the workflow on `main` (**Actions → Build → Run workflow**) and write the release notes, or push an annotated tag whose message is the release notes:

```sh
git tag -a v1.3.0 -m "What changed"
git push origin v1.3.0
```

The workflow then creates the release `vX.Y.Z` with that `Hotwire.exe`, and every Hotwire updates to it. Release notes are required.

To build locally you need Rust (rustup, `x86_64-pc-windows-gnu`) and MinGW-w64:

```powershell
winget install --id BrechtSanders.WinLibs.POSIX.UCRT -e
```
```powershell
.\build.ps1
```

`build.ps1` puts MinGW on the PATH, builds the release into `dist\Hotwire.exe` (and copies it to `-Out <path>` if given). `release.ps1 -Notes "What changed"` still releases from your own machine. `build.rs` gives the exe its icon and version with MinGW's `windres`. Tests: `cargo test --release` (with MinGW on the PATH). `Hotwire.exe --selftest` writes the release lookup (every runner), the Portwatch ranking, GPU and the folders it finds to `selftest.txt`.

Written in Rust with [egui](https://github.com/emilk/egui). HTTPS uses Windows' own TLS (native-tls / SChannel), so nothing is compiled in C.
