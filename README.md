<h1>
  <img src="assets/icons/png/mousehop-512.png" alt="Mousehop icon" width="72" height="72" align="middle">
  &nbsp;Mousehop
</h1>

[![CI](https://github.com/jondkinney/mousehop/actions/workflows/rust.yml/badge.svg)](https://github.com/jondkinney/mousehop/actions/workflows/rust.yml) [![Cachix](https://github.com/jondkinney/mousehop/actions/workflows/cachix.yml/badge.svg)](https://github.com/jondkinney/mousehop/actions/workflows/cachix.yml) [![Release](https://github.com/jondkinney/mousehop/actions/workflows/release.yml/badge.svg)](https://github.com/jondkinney/mousehop/actions/workflows/release.yml)

[![license: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue.svg)](./LICENSE)

> Mousehop is a fork of [lan-mouse](https://github.com/feschber/lan-mouse) by
> Ferdinand Schober ([feschber](https://github.com/feschber)) and its
> contributors. Forked in April 2026 and rebranded as Mousehop in May 2026,
> it is a modified version distributed under the same GNU GPL-3.0-or-later
> license. Huge thanks to the original author and contributors — see
> [`NOTICE`](./NOTICE) for attribution details.

Mousehop is a *cross-platform* mouse and keyboard sharing software similar to universal-control on Apple devices.
It allows for using multiple PCs via a single set of mouse and keyboard.
This is also known as a Software KVM switch.

Goal of this project is to be an open-source alternative to proprietary tools like [Synergy 2/3](https://symless.com/synergy), [Share Mouse](https://www.sharemouse.com/de/)
and other open source tools like [Deskflow](https://github.com/deskflow/deskflow) or [Input Leap](https://github.com/input-leap) (Synergy fork).

Focus lies on performance, ease of use and a maintainable implementation that can be expanded to support additional backends for e.g. Android, iOS, ... in the future.

***blazingly fast™*** because it's written in rust.

- _Now with a gtk frontend_

<p align="center">
    <img alt="The Mousehop main window: General settings, Outgoing Auto-Release threshold, paired peers, mDNS discovery, and Clipboard Privacy"
         src="screenshots/mousehop-prefs.png"
         width="420">
</p>


## Encryption

Mousehop encrypts all network traffic using the DTLS implementation provided by [WebRTC.rs](https://github.com/webrtc-rs/webrtc).
There are currently no mitigations in place for timing side-channel attacks.

## OS Support

Most current desktop environments and operating systems are fully supported, this includes
- GNOME >= 45
- KDE Plasma >= 6.1
- Most wlroots based compositors, including Sway (>= 1.8), Hyprland and Wayfire
- Windows
- MacOS


### Caveats / Known Issues

> [!Important]
> - **X11** currently only has support for input emulation, i.e. can only be used on the receiving end.
>
> - **Sway / wlroots**: Wlroots based compositors without libei support on the receiving end currently do not handle modifier events on the client side.
> This results in CTRL / SHIFT / ALT / SUPER keys not working with a sending device that is NOT using the `layer-shell` backend
>
> - **Wayfire**: If you are using [Wayfire](https://github.com/WayfireWM/wayfire), make sure to use a recent version (must be newer than October 23rd) and **add `shortcuts-inhibit` to the list of plugins in your wayfire config!**
> Otherwise input capture will not work.
>
> - **Windows**: The mouse cursor will be invisible when sending input to a Windows system if
> there is no real mouse connected to the machine.

For more detailed information about os support see [Detailed OS Support](#detailed-os-support)

### Android & IOS

A proof of concept for an Android / IOS Application by [rohitsangwan01](https://github.com/rohitsangwan01) can be found [here](https://github.com/rohitsangwan01/lan-mouse-mobile).
It can be used as a remote control for any device supported by Mousehop.

## Installation

> Mousehop is a young fork and is not yet packaged in distribution
> repositories (Arch, Fedora, nixpkgs). Until then, install from a release
> binary, the Nix flake, or build from source.

<details>
    <summary>Nix (flake)</summary>

- flake: [README.md](./nix/README.md)
</details>

<details>
    <summary>MacOS</summary>

- Download the `.dmg` for your Mac (Intel or Apple Silicon) from the releases page
- Open the `.dmg` and drag `Mousehop.app` into `Applications`
- Launch the app — release builds are signed with a Developer ID and notarized by Apple, so it opens with no Gatekeeper prompt
- After a local release build (`scripts/build-macos-release.sh`), `scripts/install-macos.sh` syncs `MousehopDev.app` into `~/bin/MousehopDev.app` (stable path for Accessibility / Input Monitoring grants)
- Use the menu bar item to open the settings window or quit Mousehop. Bundled macOS builds run as a menu bar app and do not keep a Dock icon visible.
- Grant accessibility permissions in System Settings
- While this Mac is controlling a peer, Mousehop automatically keeps macOS from starting the idle screen saver or turning off the display. The keep-awake assertion ends as soon as the cursor returns to this Mac.
- If the Mac nevertheless locks after a controlled peer sleeps or disconnects, Mousehop releases capture and shows confirmed recovery status on that peer. Use the keyboard physically attached to the Mac: Shift is a harmless wake key, then wait for the status; type the Mac password only while the peer still reports **locked**. The dialog has no password field, and Mousehop never reads or transports the password. If status becomes **unavailable**, switch the monitor to the Mac or use Touch ID, Apple Watch, or your hardware input switch instead.

</details>

<details>
    <summary>Windows</summary>

**Installer (recommended).** Download `mousehop-windows-x86_64.msi` from the
[releases page](https://github.com/jondkinney/mousehop/releases) and run it:

- Installs to `C:\Program Files\Mousehop\` (exe + GTK DLLs + SVG tray loader)
- Adds a **Mousehop** Start Menu shortcut
- Requires elevation (UAC); shows under Settings → Apps
- Unsigned builds may trigger SmartScreen — choose **More info** → **Run anyway**
- Uninstall from Settings → Apps → **Mousehop**, or
  `msiexec /x path\to\mousehop-windows-x86_64.msi`

Launch **Mousehop** from the Start Menu. No console window appears, and none has
to stay open. The installed binary is
`C:\Program Files\Mousehop\mousehop.exe`.

**Portable zip.** Download `mousehop-windows-x86_64.zip`, extract it somewhere
permanent, and run `mousehop.exe`. Keep the folder intact — the GTK DLLs next to
the exe are required. Prefer the MSI for daily use so upgrades and uninstall go
through Apps & Features.

**Local build → install.** After
`scripts/build-windows-release.ps1`, run `scripts/install-windows.ps1` to package
the MSI and install it. Packaging needs [WiX Toolset v5](https://wixtoolset.org/)
on PATH (see **Development → Windows → §5. Package and install the MSI**
below); end users of a release MSI do not need WiX or the gvsbuild GTK stack.

**Notification area.** Closing the settings window does not quit Mousehop — it
hides to the notification area (the "system tray") and keeps sharing input.

- Left-click the tray icon to show or hide the settings window
- Right-click it for **Open Mousehop** / **Quit Mousehop**
- Quitting from that menu is the only thing that stops input sharing

**Remote-control indicator.** While this Windows host is forwarding the
cursor/keyboard to a peer, a centered on-screen panel names that remote
(hostname when configured). The panel is click-through and disappears as soon
as control returns here (edge return, release bind, or auto-release). It still
appears when the settings window is hidden to the tray.

Windows 11 files new tray icons into the overflow flyout (the `^` chevron) by
default. Drag the Mousehop icon out of the flyout and onto the taskbar to keep
it visible, or find it under Settings → Personalization → Taskbar → Other system
tray icons.

**Start with Windows.** Press <kbd>Win</kbd>+<kbd>R</kbd>, run `shell:startup`,
and drop a shortcut to `C:\Program Files\Mousehop\mousehop.exe` (or your portable
`mousehop.exe`) into the folder that opens.

**Command line.** `mousehop.exe` is a GUI application, so it prints to the
terminal only when you give it something to do — `mousehop.exe cli list`,
`mousehop.exe --help`, `mousehop.exe daemon`. A plain `mousehop.exe` typed at a
prompt stays silent and detached, so closing that terminal will not take the app
with it; set `MOUSEHOP_LOG_LEVEL` (e.g. `debug`) to make a GUI launch log to the
terminal anyway. As with any Windows GUI program, the prompt returns immediately
rather than waiting for the command to finish.

Crashes are recorded either way, at
`%LOCALAPPDATA%\Mousehop\logs\panic.log`.

**Logs.** Every launch also writes a runtime log — GUI and daemon keep
separate files so their records never interleave:

- `%LOCALAPPDATA%\Mousehop\logs\mousehop-gui.log`
- `%LOCALAPPDATA%\Mousehop\logs\mousehop-daemon.log`

Connection setup (DNS resolution, dial attempts, DTLS/handshake failures)
is logged there even when no console is attached, which is where to look
when Layout or a peer connection fails. The file logs at `info` by
default; set `MOUSEHOP_LOG_LEVEL=debug` (or `trace` for per-event wire
dumps) before launching for more detail. Each file rotates to `.log.old`
at 5 MB. On macOS the same files live in `~/Library/Logs/Mousehop/`, on
Linux in `~/.local/state/mousehop/`.

</details>


<details>
    <summary>Manual Installation</summary>

First make sure to [install the necessary dependencies](#installing-dependencies-for-development--compiling-from-source).

Precompiled release binaries for Windows, MacOS and Linux are available in the [releases section](https://github.com/jondkinney/mousehop/releases).
For Windows, prefer the `.msi` installer; the portable `.zip` also includes the GTK dependencies. For other operating systems see [Installing Dependencies](#installing-dependencies-for-development--compiling-from-source).

Alternatively, the `mousehop` binary can be compiled from source (see below).

### Installing desktop file, app icon and firewall rules (optional)
```sh
# install mousehop (replace path/to/ with the correct path)
sudo cp path/to/mousehop /usr/local/bin/

# install app icon
sudo mkdir -p /usr/local/share/icons/hicolor/scalable/apps
sudo cp mousehop-gtk/resources/com.mousehop.Mousehop.svg /usr/local/share/icons/hicolor/scalable/apps

# update icon cache
gtk-update-icon-cache /usr/local/share/icons/hicolor/

# install desktop entry
sudo mkdir -p /usr/local/share/applications
sudo cp com.mousehop.Mousehop.desktop /usr/local/share/applications

# when using firewalld: install firewall rule
sudo cp firewall/mousehop.xml /etc/firewalld/services
# -> enable the service in firewalld settings
```

Instead of downloading from the releases, the `mousehop` binary
can be easily compiled via cargo or nix:

### Compiling and installing manually:
```sh
# compile in release mode
cargo build --release

# install mousehop
sudo cp target/release/mousehop /usr/local/bin/
```

### Compiling and installing via cargo:
```sh
# will end up in ~/.cargo/bin
cargo install --git https://github.com/jondkinney/mousehop
```

### Compiling and installing via nix:
```sh
# you can find the executable in result/bin/mousehop
nix-build
```
### Conditional compilation
Support for other platforms is omitted automatically based on the active
rust toolchain.

Additionally, available backends and frontends can be configured manually via
[cargo features](https://doc.rust-lang.org/cargo/reference/features.html).

E.g. if only support for sway is needed, the following command produces
an executable with support for only the `layer-shell` capture backend
and `wlroots` emulation backend:
```sh
cargo build --no-default-features --features layer_shell_capture,wlroots_emulation
```
For a detailed list of available features, checkout the [Cargo.toml](./Cargo.toml)
</details>



## Development

### Git pre-commit hook

This repository includes a local git hooks directory `.githooks/` with a `pre-commit` script that enforces formatting, lints, and tests before allowing a commit.  It is optional to enable it, but it will prevent you from committing code with failing unit tests or that needs clippy/fmt fixes. To enable the hook locally:

1. Make the hook executable:

```sh
chmod +x .githooks/pre-commit
```

2. Point git to the hooks directory (one-time per clone):

```sh
git config core.hooksPath .githooks
```

The `pre-commit` script runs `cargo fmt --all` (and fails if files were modified), `cargo clippy --workspace --all-targets --all-features -- -D warnings`, and `cargo test --workspace --all-features`.

### Dependencies & Compiling from Source
<details>
    <summary>MacOS</summary>

Match the Rust host to your Homebrew prefix. On Apple Silicon use `/opt/homebrew` with an `aarch64-apple-darwin` toolchain (avoid a Rosetta/`x86_64` shell linking against arm64 dylibs, or `/usr/local` Intel Homebrew mixed into `PATH`/`PKG_CONFIG_PATH`). On Intel Macs use `/usr/local` with `x86_64-apple-darwin`.

```sh
# Install dependencies (librsvg provides rsvg-convert for the icon script;
# libgit2 is required by the mousehop build script / shadow-rs)
brew install gtk4 libadwaita pkg-config imagemagick librsvg libgit2
```

`cargo install cargo-bundle` for **0.12.0** currently fails to compile (`sigstore` 0.14.0 hits `E0283` when `hybrid-array` is in the graph). Until upstream bumps the dep, install a patched copy that uses `sigstore` 0.15.0:

```sh
tmpdir=$(mktemp -d)
cd "$tmpdir"
curl -sL https://static.crates.io/crates/cargo-bundle/cargo-bundle-0.12.0.crate | tar xz
cd cargo-bundle-0.12.0
python3 - <<'PY'
from pathlib import Path
p = Path("Cargo.toml")
text = p.read_text()
old = '[dependencies.sigstore]\nversion = "0.14.0"'
new = '[dependencies.sigstore]\nversion = "0.15.0"'
if old not in text:
    raise SystemExit("sigstore 0.14.0 pin not found; crate may already be fixed")
p.write_text(text.replace(old, new, 1))
print("bumped sigstore -> 0.15.0")
PY
cargo install --path . --force
```

`rust-toolchain.toml` pins Rust **1.95.0**. Build the `.app` from the `mousehop/` crate directory so cargo-bundle resolves the icon, menu-bar template, and `osx.info_plist_exts` globs against that CWD (running from the workspace root silently drops them):

```sh
# Preferred: full local release build (creates a stable "Mousehop Dev"
# signing identity if needed, vendors dylibs, syncs MousehopDev.app).
# Uses the DEV-badged app icon (assets/icons/png/mousehop-DEV-512.png);
# tagged GitHub releases still build the production icon from the SVG.
scripts/build-macos-release.sh

# Or step by step:
scripts/create-macos-dev-cert.sh   # once; idempotent
scripts/makeicns.sh ./assets/icons/png/mousehop-DEV-512.png   # or bare makeicns.sh for production
(cd mousehop && cargo bundle --release)
scripts/copy-macos-dylib.sh target/release/bundle/osx/Mousehop.app/Contents/MacOS/mousehop
```

The finished app is at `target/release/bundle/osx/Mousehop.app`; the Build Exe task also syncs it to `MousehopDev.app` at the repo root.

To install the local release for daily use:

```sh
scripts/build-macos-release.sh
scripts/install-macos.sh
```

That syncs `MousehopDev.app` into `~/bin/MousehopDev.app`. The **Deploy and Run Exe** action button builds, installs there, and launches with `open` (detached).

**Stable local signing (TCC).** Ad-hoc signatures (`codesign -s -`) pin Accessibility / Input Monitoring grants to a per-build cdhash, so every rebuild looks like a new app. `scripts/create-macos-dev-cert.sh` installs a self-signed **"Mousehop Dev"** identity in your login keychain; `copy-macos-dylib.sh` prefers that identity when present. After the first signed build, re-enable Mousehop once under System Settings → Privacy & Security → Accessibility (old ad-hoc grants do not transfer). Later rebuilds keep the grant. Prefer launching from `~/bin/MousehopDev.app` after install so grants stay on one path. Verify with:

```sh
codesign -d -r- ~/bin/MousehopDev.app
# expect: certificate leaf = H"…", not cdhash
```
</details>

<details>
    <summary>Ubuntu and derivatives</summary>

```sh
sudo apt install libadwaita-1-dev libgtk-4-dev libx11-dev libxtst-dev
```
</details>

<details>
    <summary>Arch and derivatives</summary>

```sh
sudo pacman -S libadwaita gtk libx11 libxtst
```
</details>

<details>
    <summary>Fedora and derivatives</summary>

```sh
sudo dnf install libadwaita-devel libXtst-devel libX11-devel
```
</details>
<details>
    <summary>Nix</summary>

```sh
nix-shell .
```
</details>
<details>
    <summary>Nix (flake)</summary>

```sh
nix develop
```
</details>

<details>
    <summary>Windows</summary>

Build Mousehop on Windows with the MSVC toolchain and a GTK 4 + Libadwaita stack from
[gvsbuild](https://github.com/wingtk/gvsbuild). Official gtk-rs notes:
[gtk-rs.org installation (Windows)](https://gtk-rs.org/gtk4-rs/stable/latest/book/installation_windows.html).

#### 1. Prerequisites

- [Rustup](https://www.rust-lang.org/tools/install) / MSVC host (`rustup default stable-msvc`).
  Admin PowerShell if needed: `winget install Rustlang.Rustup`
- [Python 3](https://www.python.org/downloads/) on `PATH` (needed for gvsbuild)
- [Git for Windows](https://gitforwindows.org/)
- [MSYS2](https://www.msys2.org/) at `C:\msys64` (`winget install MSYS2.MSYS2`)
- Visual Studio **2022** or **2026** with **Desktop development with C++**
  (Community / Professional / Build Tools all work)
- Optional: [uv](https://docs.astral.sh/uv/) for installing gvsbuild (`uv tool install gvsbuild`)

#### 2. Install gvsbuild and build GTK + Libadwaita

Do this in a **regular** PowerShell. Prefer a working directory **outside** this repo
(for example `C:\gtk-build`). Mousehop pins Rust via `rust-toolchain.toml`; if
gvsbuild runs inside the checkout, that pin can break `cargo install cargo-c` while
building `librsvg`.

```powershell
# Recommended: matches CI until a gvsbuild release includes the cargo-c PATH fix
# https://github.com/wingtk/gvsbuild/pull/1803
py -m pip install --user git+https://github.com/wingtk/gvsbuild.git@6e67071890322a58d4d14ccd9fc4a61cc8494006

# Ensure Python Scripts (gvsbuild.exe) is on PATH, then open a new PowerShell if needed.
# Or: uv tool install gvsbuild

# Use the VS edition you have. gvsbuild defaults to vs2022; VS 2026 needs --vs-ver vs2026.
# Cold build can take a long time. Output lands in C:\gtk-build\gtk\x64\release
Set-Location C:\gtk-build
gvsbuild build --vs-ver vs2026 --msys-dir=C:\msys64 --configuration release gtk4 libadwaita
```

Release packaging also builds `librsvg` (SVG tray icon). The release zip, MSI,
and `scripts/build-windows-release.ps1` stage not only `bin\*.dll` but also the
gdk-pixbuf SVG loader tree (`lib\gdk-pixbuf-2.0\2.10.0\loaders\pixbufloader_svg.dll`
plus `loaders.cache`). Without that loader, a side-by-side GTK copy shadows a
working install on `PATH` and the notification-area glyph stays blank (a
bundled PNG fallback still shows an icon). CI builds `gtk4` + `libadwaita`
only; that is enough to compile. To match the release zip / MSI deps:

```powershell
gvsbuild build --vs-ver vs2026 --msys-dir=C:\msys64 --configuration release gtk4 libadwaita librsvg
```

**Incremental / missing Libadwaita only.** If `gtk4` is already installed under
`C:\gtk-build\gtk\x64\release` but `libadwaita-1.pc` is missing (Cargo fails with
`pkg-config` / `libadwaita-1`):

```powershell
Set-Location C:\gtk-build
gvsbuild build --vs-ver vs2026 --msys-dir=C:\msys64 --configuration release --no-deps --fast-build libadwaita
```

**`librsvg` failures**

- **Rust toolchain pin:** run gvsbuild from outside the Mousehop checkout (see above),
  or temporarily unset `RUSTUP_TOOLCHAIN` / move out of the directory that contains
  `rust-toolchain.toml`.
- **Git shadowing MSYS2:** if Meson picks Git's `usr\bin` tools instead of MSYS2,
  temporarily rename `C:\Program Files\Git\usr\bin` and `C:\Program Files\Git\bin`
  (admin shell), re-run gvsbuild, then restore those folders (same workaround CI uses).

Confirm the stack before building Mousehop:

```powershell
Test-Path C:\gtk-build\gtk\x64\release\lib\pkgconfig\gtk4.pc
Test-Path C:\gtk-build\gtk\x64\release\lib\pkgconfig\libadwaita-1.pc
& C:\gtk-build\gtk\x64\release\bin\pkgconf.exe --modversion libadwaita-1
```

#### 3. Environment variables

Set these as [user environment variables](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_environment_variables),
then open a **new** PowerShell (or IDE terminal):

| Variable | Value |
| --- | --- |
| `Path` (prepend) | `C:\gtk-build\gtk\x64\release\bin` |
| `PKG_CONFIG` | `C:\gtk-build\gtk\x64\release\bin\pkgconf.exe` |
| `PKG_CONFIG_PATH` | `C:\gtk-build\gtk\x64\release\lib\pkgconfig` |
| `Lib` (prepend or create) | `C:\gtk-build\gtk\x64\release\lib` |

Persist from PowerShell:

```powershell
$gtkBin = "C:\gtk-build\gtk\x64\release\bin"
$gtkLib = "C:\gtk-build\gtk\x64\release\lib"
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$gtkBin*") {
    [Environment]::SetEnvironmentVariable("Path", "$gtkBin;$userPath", "User")
}
[Environment]::SetEnvironmentVariable("PKG_CONFIG", "$gtkBin\pkgconf.exe", "User")
[Environment]::SetEnvironmentVariable("PKG_CONFIG_PATH", "$gtkLib\pkgconfig", "User")
$userLib = [Environment]::GetEnvironmentVariable("Lib", "User")
if (-not $userLib) {
    [Environment]::SetEnvironmentVariable("Lib", $gtkLib, "User")
} elseif ($userLib -notlike "*gtk-build*") {
    [Environment]::SetEnvironmentVariable("Lib", "$gtkLib;$userLib", "User")
}
```

Session-only alternative (current shell only):

```powershell
$env:Path = "C:\gtk-build\gtk\x64\release\bin;$env:Path"
$env:PKG_CONFIG = "C:\gtk-build\gtk\x64\release\bin\pkgconf.exe"
$env:PKG_CONFIG_PATH = "C:\gtk-build\gtk\x64\release\lib\pkgconfig"
$env:Lib = "C:\gtk-build\gtk\x64\release\lib;$env:Lib"
```

#### 4. Build Mousehop

From the repo root:

```powershell
cargo build --workspace
# or
cargo build -p mousehop --release
```

For a runnable local/dev folder (exe + GTK DLLs + SVG pixbuf loader), use
`scripts/build-windows-release.ps1`. That script sets `MOUSEHOP_DEV_ICON=1` so
the staged `mousehop.exe` embeds the DEV-badged icon
(`assets/icons/ico/mousehop-DEV.ico`). Plain `cargo build` and tagged GitHub
releases leave the env unset and ship without that badge.

`target\release\mousehop.exe` (and the debug build) need the GTK DLLs from
`C:\gtk-build\gtk\x64\release\bin` on `PATH`, or copied next to the exe (as the
release zip / MSI / `scripts/build-windows-release.ps1` stage does). When copying
DLLs beside the exe, also ship the gdk-pixbuf SVG loader under
`lib\gdk-pixbuf-2.0\2.10.0\` so the tray icon can rasterize the SVG glyph.

#### 5. Package and install the MSI

The MSI is a per-machine WiX v5 installer that harvests the staged folder into
`C:\Program Files\Mousehop\` (same payload as the portable zip: exe, GTK DLLs,
SVG loader tree) and adds a Start Menu shortcut. Authoring lives in
[`packaging/windows/Mousehop.wxs`](packaging/windows/Mousehop.wxs). Product
version comes from `[workspace.package] version` in the root `Cargo.toml`.
GitHub Release CI builds and uploads both
`mousehop-windows-x86_64.zip` and `mousehop-windows-x86_64.msi`.

**One-time packaging prereq** (.NET SDK required; end users of a release MSI do
not need this):

```powershell
dotnet tool install --global wix --version 5.0.2
wix extension add -g WixToolset.UI.wixext/5.0.2
wix --version   # expect 5.x
```

**Build + install for daily use** (UAC prompt for `msiexec`):

```powershell
scripts/build-windows-release.ps1
scripts/install-windows.ps1
```

`install-windows.ps1` will run the release build if the stage folder is missing,
then call `scripts/package-windows-msi.ps1` and `msiexec /i` (quiet `/qn` by
default). Installed path: `C:\Program Files\Mousehop\mousehop.exe`.

**Package only** (produce the MSI without installing):

```powershell
scripts/build-windows-release.ps1
scripts/package-windows-msi.ps1
# → target\release\mousehop-windows-x86_64.msi
```

| Env var | Purpose |
| --- | --- |
| `MOUSEHOP_WINDOWS_STAGE` | Override stage dir (default `target\release\mousehop-windows`) |
| `MOUSEHOP_MSI_OUT` | Override MSI output path |
| `MOUSEHOP_MSI_UI=1` | Show the WiX installer UI instead of quiet `/qn` |
| `MOUSEHOP_GTK_ROOT` | Override gvsbuild prefix for `build-windows-release.ps1` |

Uninstall from Settings → Apps → **Mousehop**, or
`msiexec /x target\release\mousehop-windows-x86_64.msi`. Re-running a newer MSI
upgrades in place (fixed UpgradeCode in `Mousehop.wxs`).

Verify:

```powershell
cargo test --workspace
```

To skip the GTK frontend and avoid needing the GTK stack:

```powershell
cargo build -p mousehop --no-default-features --release
```

(`cargo build --workspace --no-default-features` still compiles the `mousehop-gtk`
workspace member, so prefer `-p mousehop` when omitting GTK.)
</details>

## Usage
<details>
    <summary>Gtk Frontend</summary>

By default the gtk frontend will open when running `mousehop`.

To connect a device you want to control, simply click the `Add` button and enter the hostname
of the device.

On the *remote* device, authorize your *local* device for incoming traffic using the `Authorize` button
under the "Incoming Connections" section.
The fingerprint for authorization can be found under the general section of your *local* device.
It is of the form "aa:bb:cc:..."

Authorized devices can be persisted using the configuration file (see [Configuration](#configuration)).

If the device still can not be entered, make sure you have UDP port `4252` (or the one selected) opened up in your firewall.
</details>

<details>
    <summary>Command Line Interface</summary>

The cli interface can be accessed by passing `cli` as a commandline argument.
Use
```sh
mousehop cli help
```
 to list the available commands and
```sh
mousehop cli <cmd> help
```
for information on how to use a specific command.

</details>

<details>
    <summary>Daemon Mode</summary>

Mousehop can be launched in daemon mode to keep it running in the background (e.g. for use in a systemd-service).

To do so, use the `daemon` subcommand:

```sh
mousehop daemon
```
</details>

## Systemd Service

In order to start mousehop with a graphical session automatically,
the [systemd-service](service/mousehop.service) can be used:

Copy the file to `~/.config/systemd/user/` and enable the service:

```sh
cp service/mousehop.service ~/.config/systemd/user
systemctl --user daemon-reload
systemctl --user enable --now mousehop.service
```

Choosing **Quit Mousehop** from the Linux tray stops the running user service
without disabling it. An enabled service therefore starts automatically again
with the next graphical session.

> [!Important]
> Make sure to point `ExecStart=/usr/bin/mousehop daemon` to the actual `mousehop` binary (in case it is not under `/usr/bin`, e.g. when installed manually.


## Configuration
To automatically load clients on startup, the file `$XDG_CONFIG_HOME/mousehop/config.toml` is parsed.
`$XDG_CONFIG_HOME` defaults to `~/.config/`.

To create this file you can copy the following example config:

### Example config
> [!TIP]
> key symbols in the release bind are named according
> to their names in [input-event/src/scancode.rs#L172](input-event/src/scancode.rs#L176).
> This is bound to change

```toml
# example configuration

# configure release bind
release_bind = [ "KeyA", "KeyS", "KeyD", "KeyF" ]

# optional port (defaults to 4252)
port = 4252

# list of authorized tls certificate fingerprints that
# are accepted for incoming traffic
[authorized_fingerprints]
"bc:05:ab:7a:a4:de:88:8c:2f:92:ac:bc:b8:49:b8:24:0d:44:b3:e6:a4:ef:d7:0b:6c:69:6d:77:53:0b:14:80" = "iridium"
# Optional object form can set natural_scroll / mouse_sensitivity /
# clipboard_receive per peer. On macOS, Natural scrolling from System
# Settings is applied automatically for injected scroll; leave
# natural_scroll = false unless you want an extra per-peer invert.

# define a client on the right side with host name "iridium"
[[clients]]
# position (left | right | top | bottom)
position = "right"
# hostname
hostname = "iridium"
# activate this client immediately when mousehop is started
activate_on_startup = true
# optional list of (known) ip addresses
ips = ["192.168.178.156"]

# define a client on the left side with IP address 192.168.178.189
[[clients]]
position = "left"
# The hostname is optional: When no hostname is specified,
# at least one ip address needs to be specified.
hostname = "thorium"
# ips are optional: peers running mousehop advertise every interface
# over mDNS, so a hostname alone discovers them all
# optional port
port = 4252
# optional base policy: "auto" (default) or "fastest"
mode = "fastest"
# Synergy/Barrier/Deskflow-compatible modifier remap for this peer
# (applied on this sender while controlling the peer)
key_map = { meta = "ctrl", super = "ctrl" }
# optional: cross this edge only while either Control key is held
require_crossing_modifier = true
crossing_modifier = "control"
```

Where `left` can be either `left`, `right`, `top` or `bottom`.

### Shared spatial layout (per-monitor)

For Teleport-style placement of each machine’s **rigid monitor set** in
shared continuous X/Y space, see [SHARED_LAYOUT.md](SHARED_LAYOUT.md).
Configuration lives in `workspace.toml` beside `config.toml`. First-time
placement uses **Layout** on an outgoing client row (connects the peer,
then opens the planner with that peer selected). **Shared layout…** (header and
About → build) edits an already-applied workspace only. Authority drags host
groups (not individual monitors); followers are view-only. The outgoing
Position combo is removed from the GUI; Apply Layout syncs each client’s
legacy `position` in `config.toml` to the canvas adjacency edge so capture
barriers match the planner. Peers without the shared-workspace capability keep the
four-edge `position` model above. Manual Win/macOS checks:
[docs/manual-spatial-checklist.md](docs/manual-spatial-checklist.md).

### Per-client key maps (Synergy-compatible)

Each outgoing client can remap modifier families with the same vocabulary
as Synergy / Barrier / Deskflow / Input Leap: `shift`, `ctrl`, `alt`,
`altgr`, `meta`, `super`, and target `none`. Remaps apply on this sender
while controlling that peer (all OS builds).

```toml
# Swap Ctrl and Super/Command/Windows for a Mac peer
key_map = { ctrl = "meta", meta = "ctrl" }
```

On Mousehop's wire path, Command / Win / Super share the Meta family, so
`meta` and `super` are aliases for the same keys. Setting both to different
targets is rejected.

#### Example: Command as Control

The common Mac→Windows/Linux case is a one-way Meta/Super→Ctrl map (physical
Control stays Control):

```toml
key_map = { meta = "ctrl", super = "ctrl" }
```

Legacy configs with `command_as_ctrl = true` migrate to that map on load and
are rewritten as `key_map` on the next save. The outgoing client row sets the
same mapping with the **Super / Command maps to** dropdown set to Ctrl.

### Require a modifier to cross

Each outgoing client has an optional **Require Modifier to Cross** switch. When
enabled, moving into that client's configured edge does nothing unless the
selected modifier is currently held; with the modifier held, crossing behaves
exactly like automatic crossing. Either the left or right key works. On
backends that expose held-modifier state at the boundary, Mousehop checks it
before locking or hiding the pointer, so a blocked crossing rests at the local
OS edge without a grab/release delay. This preflight is skipped entirely while
the switch is off.

Choose Control, Alt/Option, Shift, or Super/Command/Windows in the GUI. The
equivalent `[[clients]]` settings are `require_crossing_modifier = true` and
`crossing_modifier = "control"`, `"alt"`, `"shift"`, or `"super"`. The
default is off, so existing clients retain automatic edge crossing. On
Windows (and other backends that steal input while capturing), held gate
modifiers are released locally for the duration of capture so the host OS
does not keep them stuck after a swallowed key-up, then restored on return
if they are still physically held.

### Multi-homed peers (interfaces, latency, locking)

A peer with more than one address — e.g. a laptop wired *and* on Wi-Fi
at the same time — advertises **every interface's** address over mDNS,
so mousehop discovers them all without you pinning anything. By default
it races them and uses whichever connects first, which can flap onto a
slow Wi-Fi path. The GUI's **Connection Address** dropdown lists every
candidate as `<ip> — Wired/Wi-Fi · <latency>` (the interface kind is
advertised by the peer; latency is a lightweight background probe), and
offers:

- **Auto** (default): race all candidates, biased toward the
  mDNS-advertised primary interface.
- **Fastest**: prefer the lowest-latency reachable candidate and stay
  on it (sticky). It only switches when the active path dies or another
  is *sustainedly and substantially* faster, so it never flaps. Fully
  portable — works on any network with no configuration.
- **A specific address**: pin the connection to that IP **on the
  current network only**. The pin is sticky (no silent failover) and is
  scoped by a network fingerprint (the default-gateway MAC), so a pin
  set at home doesn't break connectivity on a different LAN — there,
  mousehop falls back to the base `mode`.

`mode` persists on the `[[clients]]` entry; per-network pins persist
under a `network_locks` table (keyed by network fingerprint, numeric
IPs only). Discovered addresses, latency, and interface labels are live
runtime state and are not persisted.

## Clipboard Sync

Optional bi-directional clipboard text sync between paired peers. Disabled by default; enable per pair from the GUI or by editing `config.toml`.

### Per-client gate

Clipboard sync is a single local toggle on each outgoing `[[clients]]` entry (`clipboard_send`). When true, this host both:

- Propagates its clipboard copies to that peer, and
- Applies clipboard text arriving from that peer to the local clipboard.

The peer must enable the matching toggle on its own outgoing client entry for its participation. There is no separate accept setting on authorized / incoming peers — only this host's client-row setting decides what lands on this clipboard.

Defaults are `false`.

### Limitations

- **Text only**. No images, files, RTF/HTML, or multi-format pasteboard.
- **4 KiB max payload** (originator fingerprint + content + length prefixes, conservative against typical UDP MTU). Larger copies are dropped at the sender with a debug log; the local clipboard is unaffected.
- **UTF-8 only**. Invalid byte sequences are rejected.
- Polling-based change detection (no native pasteboard event API exists on macOS), so very rapid recopies within a single poll tick may be coalesced.

### App-source suppression

A per-OS suppression list lets you mark applications whose clipboard contents must never propagate (password managers, sensitive editors, Apple Messages, etc.). The frontmost app at the moment of copy is checked against the host-OS slot of `clipboard_suppress_apps`:

```toml
[clipboard_suppress_apps]
macos = ["com.1password.1password", "com.apple.MobileSMS"]
windows = ["1Password.exe"]
linux_wayland = ["org.keepassxc.KeePassXC"]
linux_x11 = ["KeePassXC"]
```

Each machine reads/writes only the slot matching its own OS — the others round-trip untouched, so a single config can be shared across machines (dotfiles / Syncthing / etc.) without any one machine bleeding identifiers into the wrong section.

The GUI exposes this via **Clipboard Privacy → Manage**: a searchable picker of the apps currently running on this device (with name + icon), plus a list of currently-suppressed apps with one-click removal.

### Automatic suppression on macOS

In addition to the user list, macOS clipboards stamped with the [`org.nspasteboard.ConcealedType`](https://nspasteboard.org/) UTI (the community convention used by 1Password, Bitwarden, KeePassXC, and most modern password managers) are auto-suppressed without needing a manual entry.

### Loop prevention for 3+ peer fan-out

The wire frame carries the originator's TLS certificate fingerprint. The Service tracks `(originator_fp, content_hash)` for 1 second to prevent rebroadcast cycles in N-peer topologies (A→B→C won't echo back to A).

## Roadmap
- [x] Graphical frontend (gtk + libadwaita)
- [x] respect xdg-config-home for config file location.
- [x] IP Address switching
- [x] Liveness tracking Automatically ungrab mouse when client unreachable
- [x] Liveness tracking: Automatically release keys, when server offline
- [x] MacOS KeyCode Translation
- [x] Libei Input Capture
- [x] MacOS Input Capture
- [x] Windows Input Capture
- [x] Encryption
- [ ] X11 Input Capture
- [ ] Latency measurement and visualization
- [ ] Bandwidth usage measurement and visualization
- [x] Clipboard support (text, per-pair, with app-source suppression)


## Detailed OS Support

In order to use a device for sending events, an **input-capture** backend is required, while receiving events requires
a supported **input-emulation** *and* **input-capture** backend.

A suitable backend is chosen automatically based on the active desktop environment / compositor.

The following sections detail the emulation and capture backends provided by mousehop and their support in desktop environments / operating systems.

### Input Emulation Support

| Desktop / Backend         | wlroots                  | libei                    | remote-desktop portal    | windows                  |   macos                                | x11                |
|---------------------------|--------------------------|--------------------------|--------------------------|--------------------------|----------------------------------------|--------------------|
| Wayland (wlroots)         | :heavy_check_mark:       |                          |                          |                          |                                        |                    |
| Wayland (KDE)             |                          | :heavy_check_mark:       | :heavy_check_mark:       |                          |                                        |                    |
| Wayland (Gnome)           |                          | :heavy_check_mark:       | :heavy_check_mark:       |                          |                                        |                    |
| Windows                   |                          |                          |                          | :heavy_check_mark:       |                                        |                    |
| MacOS                     |                          |                          |                          |                          |   :heavy_check_mark:                   |                    |
| X11                       |                          |                          |                          |                          |                                        | :heavy_check_mark: |

- `wlroots`: This backend makes use of the [wlr-virtual-pointer-unstable-v1](https://wayland.app/protocols/wlr-virtual-pointer-unstable-v1) and [virtual-keyboard-unstable-v1](https://wayland.app/protocols/virtual-keyboard-unstable-v1) protocols and is supported by most wlroots based compositors.
- `libei`: This backend uses [libei](https://gitlab.freedesktop.org/libinput/libei) and is supported by GNOME >= 45 or KDE Plasma >= 6.1.
- `xdp`: This backend uses the [freedesktop remote-desktop-portal](https://flatpak.github.io/xdg-desktop-portal/#gdbus-org.freedesktop.portal.RemoteDesktop) and is supported on GNOME and Plasma.
- `x11`: Backend for X11 sessions.
- `windows`: Backend for Windows.
- `macos`: Backend for MacOS.



### Input Capture Support

| Desktop / Backend         | layer-shell              | libei                    | windows                  |   macos                                | x11 |
|---------------------------|--------------------------|--------------------------|--------------------------|----------------------------------------|-----|
| Wayland (wlroots)         | :heavy_check_mark:       |                          |                          |                                        |     |
| Wayland (KDE)             | :heavy_check_mark:       | :heavy_check_mark:       |                          |                                        |     |
| Wayland (Gnome)           |                          | :heavy_check_mark:       |                          |                                        |     |
| Windows                   |                          |                          | :heavy_check_mark:       |                                        |     |
| MacOS                     |                          |                          |                          |   :heavy_check_mark:                   |     |
| X11                       |                          |                          |                          |                                        | WIP |

- `layer-shell`: This backend creates a single pixel wide window on the edges of Displays to capture the cursor using the [layer-shell protocol](https://wayland.app/protocols/wlr-layer-shell-unstable-v1).
- `libei`: This backend uses [libei](https://gitlab.freedesktop.org/libinput/libei) and is supported by GNOME >= 45 or KDE Plasma >= 6.1.
- Hyprland automatically prefers `layer-shell` capture because monitor hotplug can make its input-capture portal publish transient pointer barriers that tear down the EIS keyboard seat. An explicit backend selection still takes precedence.
- Current peers exchange their full logical monitor topology, allowing cross-screen entry, return tracking, and cursor warps to follow exposed edges in stepped or negative-origin multi-monitor layouts. Older peers continue to use rectangular display bounds.
- On layer-shell, local fallback returns explicitly place the cursor at the current display edge after releasing the pointer lock when the compositor supports virtual-pointer input. Other compositors use the pointer-lock position hint.
- `windows`: Backend for input capture on Windows.
- `macos`: Backend for input capture on MacOS.
- `x11`: TODO (not yet supported)
