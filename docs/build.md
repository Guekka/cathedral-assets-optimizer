# Build CAO from source

CAO is built as a Rust executable with a Slint desktop UI and the existing CLI. CMake is used only to
unpack fixture archives and run the Rust test suite.

The app is the workspace's root package (`src/` and `tests/`); the reusable Bethutil crate lives in
`crates/bethutil/`, with its archived test fixtures in `crates/bethutil/tests/fixtures/`.

## Requirements

- Rust 1.88 or later with Cargo
- A native C/C++ toolchain and the platform graphics/windowing development libraries required by
  Slint and third-party Rust dependencies such as `nifly`
- CMake 3.21 or later and Ninja to run the fixture-backed CTest suite

## Build the executable

From the repository root:

```sh
cargo build --locked --release --bin Cathedral_Assets_Optimizer
```

The executable is written to `target/release/`. Launching it without arguments opens the desktop UI;
use `--cli` for headless runs. On Windows, build from a Visual Studio Developer PowerShell so Cargo
can find the MSVC toolchain.

## Test

Configure and run the complete Rust test suite, including Bethutil's archived fixtures:

```sh
cmake --preset rust-tests
ctest --preset rust-tests
```

The `rust-tests` preset uses Ninja and writes fixtures and build output under `build-rust/`.

## Linux release bundle

The Linux CI bundle is built on Ubuntu 24.04 against system libraries, so it does not depend on
Nix-store paths. It is not a fully static or AppImage package: it needs a compatible glibc and the
host's usual X11/Wayland, XKB, graphics, font, and zlib runtime libraries. Older distributions may
need a newer runtime.

## Linux with Nix

The repository flake provides Rust, CMake, Ninja, a native compiler, zlib, and the Linux graphics,
windowing, and font dependencies used by Slint:

```sh
nix develop
cargo build --locked --release --bin Cathedral_Assets_Optimizer
cmake --preset rust-tests
ctest --preset rust-tests
```

Generate the bundled dependency notices after dependency updates with:

```sh
mkdir -p target
cargo about generate --workspace --locked about.hbs --output-file target/THIRD_PARTY_NOTICES.html
```
