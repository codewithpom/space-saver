# Recipes

A recipe is a small TOML file that tells space-saver where a cache or build folder lives, and what happens if it goes. Each file in this folder is one built-in recipe. Files a person adds locally follow the same format, but they are always Review.

## Fields

- `id`: lowercase letters, digits, and dashes. Must be unique.
- `name`, `summary`: plain words. The summary is one sentence ending in a full stop, saying what it is and what happens if it goes.
- `tier`: `safe` (rebuilds itself, built-in only) or `review` (the person must approve).
- `paths`: fixed locations. May start with a variable such as `%LOCALAPPDATA%`. No wildcards, no `..`, no drive root.
- `folder_names` and `sibling_files`: match folders with these names, but only when the folder next to them contains one of the sibling files. Review only.
  Never matched inside `%LOCALAPPDATA%`, `%APPDATA%`, a dot folder directly below `%USERPROFILE%`, or `Program Files`, `Program Files (x86)`, and `ProgramData` at the top of a drive. Fixed `paths` are not affected.
- `contents_only`: remove what is inside the path, not the path itself. A bare `%TEMP%` is only allowed this way, with `min_age_days` of 2 or more.
- `min_age_days`: only items unchanged for this many days.
- Nested items: when one item lies inside another, only the outer one is counted, so sizes are not added twice.
- `command`: a tool's own cleanup command, as an argument list. Never a shell.
- `restore`: how the person gets the item back. Required.
- `skip_if_running`: program names that block cleanup while they run.

## Adding a recipe

1. Check the tool's real default location on Windows.
2. Prefer the tool's own cleanup command. Leave `command` out when unsure.
3. Run `cargo test -p recipes`. A change to a `safe` tier needs maintainer review.
