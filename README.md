# Cathedral Assets Optimizer

Cathedral Assets Optimizer is a tool aiming to automate asset conversion and optimization for several Bethesda games, such as Skyrim and Skyrim Special Edition.

**This page is for the in-development, experimental version of the tool. Documentation is likely outdated.**

# Build instructions

For a Windows Ninja build with a preinstalled Qt MSVC 2022 SDK, open a Visual Studio 2022 Developer PowerShell and set `QT_ROOT_DIR` to the SDK root. Set `VCPKG_ROOT` to the repository's vcpkg checkout, then run:

```powershell
$env:QT_ROOT_DIR = 'C:\Qt\6.8.3\msvc2022_64'
$env:VCPKG_ROOT = "$PWD\vcpkg"
cmake --preset ninja-windows-prebuilt-qt
cmake --build build/ninja-windows-prebuilt-qt
```

The regular `ninja-windows` and `ninja-linux` presets remain vcpkg-based; use a `*-prebuilt-qt` preset when Qt comes from an SDK or Nix.

For a Linux build using the Qt packages provided by the Nix dev shell:

```sh
nix develop
cmake --preset ninja-linux-prebuilt-qt
cmake --build build/ninja-linux-prebuilt-qt
```

All prebuilt-Qt presets use the checked-in `cmake/prebuilt-qt-ports` overlay. Its vcpkg version is a shim marker; the actual Qt version comes from the SDK or Nix package.

## Rust workspace

The repository root is a Cargo workspace with two crates:

- `rust/cao_core`: CAO's non-GUI manager and processing pipeline.
- `rust/bethutil`: Bethutil's shared Rust backend and game/archive policies.

The CAO Rust manager depends on Bethutil as a workspace path dependency. Rust owns CLI argument
parsing and run orchestration, profile parsing and built-in defaults, the settings store and
profile/per-file collection mutations, file persistence and platform paths, per-file rule matching,
Rust log-file rotation and record formatting, and the archive, plugin, mod-manager, animation, NIF,
and texture backends. C++ retains Qt startup, GUI callbacks, a Qt-facing settings projection, and
widgets; its logger bridge only forwards records and initialization to Rust. It forwards arguments to Rust
without interpreting CLI options. Each projection owns an independent opaque Rust `SettingsStore`
handle, and profile/per-file edits,
selection, snapshots, and persistence go through store commands rather than replacing Rust state
from C++ before every operation. The adapter uses `cao_core_settings_store` for mutable state,
`cao_core_profile_json` for one-shot profile helpers, and `cao_core_cli_prepare`/`cao_core_cli_run`
for CLI dispatch. Bethutil's C++ surface
is limited to GUI configuration types and the `common/string.cpp` UTF-8 shim; its backend adapters
and C ABI have been removed. The GUI manager invokes `cao_core_run_manager`.

After configuring CMake (which extracts Bethutil's archived fixtures under `build/bethutil/tests`),
run the workspace Rust tests from the repository root with:

```sh
BETHUTIL_BSA_TEST_DATA_DIR=build/bethutil/tests \
BETHUTIL_TEX_TEST_DATA_DIR=build/bethutil/tests \
CARGO_TARGET_DIR=build/rust-target \
cargo test --workspace --locked
```

See [the wiki](https://gitlab.com/G_ka/sse-assets-optimiser/wikis/Build-instructions).

For detailed Windows and Linux/Nix build instructions, see [building CAO from source](docs/build.md).

# CI distributions

GitHub Actions uploads an executable-only artifact for successful builds. A manual workflow run with `package_only` enabled packages and reports the Windows bundle without publishing it. Pushing a `v*` tag creates a GitHub Release with a Windows bundle containing the Qt runtime DLLs and plugins, uploads that bundle as a new version of the CAO7 optional file on Nexus Mods, and attaches an optional Wine/Proton `icuuc.dll` forwarder zip. Configure the repository secret `NEXUSMODS_API_KEY` before tagging a release. For Wine or Proton, extract the forwarder's `icuuc.dll` beside the executable; do not use it for native Windows.

# Features and use instructions

See [the NexusMods page](https://www.nexusmods.com/skyrimspecialedition/mods/23316).

# User guide

For a guide to choosing a mode, processing mods, profiles, patterns, and BSA options, see the
[CAO user guide](docs/user-guide.md).

Additional guides:

- [Patterns](docs/patterns.md)
- [Porting a mod from Skyrim LE to SSE](docs/porting-skyrim-le-to-sse.md)

# Command-line usage

Run CAO with `--cli`, a configured profile name, and optionally one or more mod directory paths. When paths are
provided, CAO processes each path as a single mod instead of using the profile's saved input path:

```sh
Cathedral_Assets_Optimizer --cli SSE "/path/to/Mod A" "/path/to/Mod B"
```

To load a profile from a JSON file instead of the saved settings:

```sh
Cathedral_Assets_Optimizer --cli --json "/path/to/profile.json" "/path/to/Mod A"
```

If no mod paths are provided, CAO uses the selected profile's input path and optimization mode.

# Credits

A lot of people helped me throughout the development of this tool, and I would like to thank them all.
If you feel like you should be in this list, please let me know, as I'm writing this list way after the fact.

Some tools listed here might be no longer used in the project, but I still want to thank their authors for their work.

- [Zilav](https://github.com/zilav), for his assistance and [BSArch](https://github.com/TES5Edit/TES5Edit/tree/dev/Tools/BSArchive)
- [Ousnius](https://github.com/ousnius), for his assistance and [nifly](https://github.com/ousnius/nifly)
- Microsoft, for [DirectXTex](https://github.com/Microsoft/DirectXTex) (and making it Linux-compatible!)
- [Figment](figment), for [hkxcmd](https://github.com/figment/hkxcmd)
- [Deorder](https://github.com/deorder/), for his assistance and [Libbsarch](https://github.com/deorder/libbsarch)
- [Francesc M.](francescmm), for [QLogger](https://github.com/francescmm/QLogger)
- [Feles Noctis](https://ko-fi.com/felesnoctis), [Hishy](https://www.nexusmods.com/skyrimspecialedition/users/3259968), [Alsa](https://github.com/alsa64), [Aerisarn](https://github.com/aerisarn), and many others, for tests and advice
