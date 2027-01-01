# Third-party code

## mathom

Space Saver vendors parts of mathom in `vendor/mathom`: the `core` (tree, search, treemap layout), `scanner` (folder walker), and `scanner-ntfs` (MFT reader) crates.

- Source: https://github.com/gitRasheed/mathom
- Commit: `c86c674ea59ed5b5934737073cf808cd76e8a33f`
- License: MIT, copyright (c) 2026 Rasheed Khoshnaw. The license text is in `vendor/mathom/LICENSE`.
- Local changes: benchmarks and the `oracle` parity test were removed, along with their dependencies. See `vendor/mathom/README.md`.

## Other dependencies

Other crates and npm packages are listed in `Cargo.lock` and `ui/package-lock.json`, with their own licenses.
