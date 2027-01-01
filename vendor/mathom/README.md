# Vendored from mathom

Source: https://github.com/gitRasheed/mathom at commit `c86c674ea59ed5b5934737073cf808cd76e8a33f`.
License: MIT, see `LICENSE`. Copyright (c) 2026 Rasheed Khoshnaw.

Used here: `core` (tree, search, treemap layout), `scanner` (folder walker), `scanner-ntfs` (MFT reader).

Local changes: benchmarks and the `oracle` parity test were removed, along with their dependencies. `TreemapOptions::header_px` was added to `core/src/treemap.rs` (off by default): open folders at depths 1 to 3 that are at least 90 by 60 pixels keep that much room at the top for a name.

To use less memory in `core`: `Node::mtime` became 4-byte seconds and `Node` gained `newest_file` (still 48 bytes), with `set_meta`, `set_newest_file` and `TreeBuilder::add_entry`; nodes and names are stored in chunks instead of one growing buffer; the interner's lookup is an 8-byte-a-slot table instead of a map of lists; and `treemap::layout_by` takes sizes from a function.
