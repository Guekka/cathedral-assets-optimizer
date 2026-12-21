# Cathedral Assets Optimizer

Cathedral Assets Optimizer (CAO) optimizes and converts Bethesda game assets. The full Qt interface
has been removed. The Rust executable keeps the existing CLI and includes a temporary native
confirmation dialog that runs the current folder with the built-in default FNV profile.
The former icon, stylesheets, translations, and Qt Designer forms remain as unused assets; the
temporary dialog does not load them.

## Build

Install Rust 1.88 or later and the native build tools required by the Rust dependencies, then run:

```sh
cargo build --locked --release --bin Cathedral_Assets_Optimizer
```

The executable is written to `target/release/` (`.exe` on Windows). The Nix development shell provides
the Rust toolchain and native build prerequisites:

```sh
nix develop
cargo build --locked --release --bin Cathedral_Assets_Optimizer
```

## Test

The fixture-backed test suite uses CMake/CTest to extract Bethutil's archived fixtures before running
the Rust workspace tests:

```sh
cmake --preset rust-tests
ctest --preset rust-tests
```

Rust formatting and lint checks:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

## Run CAO

Launching without arguments opens a small confirmation dialog. Accepting runs the current working
directory with the built-in default FNV profile. The dialog does not edit profiles or choose another
folder. Use `--cli` on headless systems.

Use the command line for saved profiles, JSON profiles, and explicit mod paths.

Keep the `--cli` flag for compatibility with existing invocations. Select a saved profile by name and
optionally pass one or more mod directories:

```sh
Cathedral_Assets_Optimizer --cli SSE "/path/to/Mod A" "/path/to/Mod B"
```

When mod directories are supplied, CAO processes each as a single mod. Without them, it uses the
profile's saved input path and optimization mode.

Load a profile from a JSON file instead of the saved settings:

```sh
Cathedral_Assets_Optimizer --cli --json "/path/to/profile.json" "/path/to/Mod"
```

Saved profiles are read from `settings.json` under the platform's CAO configuration directory. The
profile JSON format retains CAO's existing per-file patterns, texture/NIF/HKX options, and BSA
settings. See the [user guide](docs/user-guide.md), [patterns guide](docs/patterns.md), and
[Skyrim LE to SSE guide](docs/porting-skyrim-le-to-sse.md).

HKX conversion requires the appropriate Havok converter files in a `data` directory under the
process's current working directory, matching CAO's existing converter lookup behavior.

## Credits

- [Zilav](https://github.com/zilav), for assistance and [BSArch](https://github.com/TES5Edit/TES5Edit/tree/dev/Tools/BSArchive)
- [Ousnius](https://github.com/ousnius), for assistance and [nifly](https://github.com/ousnius/nifly)
- Microsoft, for [DirectXTex](https://github.com/Microsoft/DirectXTex)
- [Figment](figment), for [hkxcmd](https://github.com/figment/hkxcmd)
- [Deorder](https://github.com/deorder/), for assistance and [Libbsarch](https://github.com/deorder/libbsarch)
- [Feles Noctis](https://ko-fi.com/felesnoctis), [Hishy](https://www.nexusmods.com/skyrimspecialedition/users/3259968), [Alsa](https://github.com/alsa64), [Aerisarn](https://github.com/aerisarn), and many others, for testing and advice
