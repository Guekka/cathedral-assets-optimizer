# Cathedral Assets Optimizer

Cathedral Assets Optimizer (CAO) is a desktop tool for processing files used by Bethesda game mods.
It optimizes supported meshes, textures, and animations, and creates or extracts BSA archives. CAO is
not a mod installer or a plugin-conversion tool.

Launching without arguments opens the Slint desktop workflow. The **Quick tasks** workspace offers
recommended Skyrim preparation and BSA extraction/creation; **Customize** exposes reusable profiles,
operations, and ordered file rules. Input path and one/several-mod scope are shared across profiles.
The separate profile manager and preview/progress window keep the main workspace focused. Preview is
read-only and is not a backup; a real run changes files in place.

The existing command-line interface remains available with `--cli`; unused Qt UI resources and the
old Windows/C++ coverage assets have been removed.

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

Run the complete fixture-backed workspace suite with Cargo. Bethutil extracts its `.7z` test fixtures
in Rust on first use:

```sh
cargo test --locked --workspace --all-targets
```

Rust formatting and lint checks:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

## Run CAO

Launching without arguments opens the desktop UI. Use `--cli` on headless systems.

Use the command line for saved profiles, JSON profiles, and explicit mod paths.

Keep the `--cli` flag for compatibility with existing invocations. Select a saved profile by name and
optionally pass one or more mod directories:

```sh
Cathedral_Assets_Optimizer --cli SSE "/path/to/Mod A" "/path/to/Mod B"
```

When mod directories are supplied, CAO processes each as a single mod. Without them, it uses the
shared input path and one/several-mod scope from settings. Settings and profile JSON use a single
canonical schema; old CAO JSON files must be recreated before use.

Load a profile from a JSON file instead of the saved settings:

```sh
Cathedral_Assets_Optimizer --cli --json "/path/to/profile.json" "/path/to/Mod"
```

Saved profiles are read from `settings.json` under the platform's CAO configuration directory. Profile
JSON contains CAO's per-file patterns, texture/NIF/HKX options, BSA settings, and run context in the
canonical schema documented in the guides. See the [user guide](docs/user-guide.md), [patterns guide](docs/patterns.md), and
[Skyrim LE to SSE guide](docs/porting-skyrim-le-to-sse.md).

HKX conversion requires the appropriate Havok converter files in a `data` directory under the
process's current working directory, matching CAO's existing converter lookup behavior.

## Credits

- [Zilav](https://github.com/zilav), for assistance
  and [BSArch](https://github.com/TES5Edit/TES5Edit/tree/dev/Tools/BSArchive)
- [Ousnius](https://github.com/ousnius), for assistance and [nifly](https://github.com/ousnius/nifly)
- Microsoft, for [DirectXTex](https://github.com/Microsoft/DirectXTex)
- [Figment](figment), for [hkxcmd](https://github.com/figment/hkxcmd)
- [Deorder](https://github.com/deorder/), for assistance and [Libbsarch](https://github.com/deorder/libbsarch)
- [Feles Noctis](https://ko-fi.com/felesnoctis), [Hishy](https://www.nexusmods.com/skyrimspecialedition/users/3259968), [Alsa](https://github.com/alsa64), [Aerisarn](https://github.com/aerisarn),
  and many others, for testing and advice

## Licensing

The CAO application and Rust source packages use GPL-3.0-only; see [LICENSE](LICENSE) and
[NOTICE.md](NOTICE.md). Third-party license notices are generated for release bundles from the locked
dependency graph; see [the build guide](docs/build.md).
