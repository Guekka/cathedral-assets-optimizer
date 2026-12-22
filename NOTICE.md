# Licensing and distribution

Cathedral Assets Optimizer and its Rust source packages are licensed under **GNU GPL version 3 only**;
see [`LICENSE`](LICENSE). The Bethutil component retains its `Copyright (c) 2021 Edgar B` attribution.

The source corresponding to each release is published at
<https://github.com/Guekka/cathedral-assets-optimizer>; use the matching release tag for its source
archive.

Third-party component notices are generated into release bundles from the locked Cargo workspace:

```sh
mkdir -p target
cargo about generate --workspace --locked about.hbs --output-file target/THIRD_PARTY_NOTICES.html
```
