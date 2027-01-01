# Contributing

Thanks for looking at Space Saver. Read `README.md` first, especially the Safe, Review, and Protected tiers. Those rules are the reason the cleaner can be trusted.

## Testing

Rust, from the repository root:

```
cargo test --workspace
cargo clippy --workspace -- -D warnings
```

Interface, from `ui`, after `npm ci`:

```
npx tsc --noEmit
npx vitest run
npx vite build
```

Do not mark tests `#[ignore]` to get a change through. If a test looks wrong, open an issue and say why.

## Adding a recipe

A recipe is a small TOML file in `recipes/`. `recipes/README.md` lists every field and what it means.

1. Check the tool's real default location on Windows.
2. Copy an existing recipe and change the fields.
3. Prefer the tool's own cleanup command. Leave `command` out when unsure.
4. Run `cargo test -p recipes`.

New recipes start as **Review**. A Review item waits for a person to approve it, and it goes to the Recycle Bin. Only a maintainer can move a recipe to **Safe**, because Safe items are deleted for good with no approval step. A change to the `safe` tier needs maintainer review.

## Changes to the cleaner

Changes to `crates/cleaner` need tests and a second reader. Cleaner tests run only on temporary folders. Do not write tests that touch real user data.

## Contributor agreement

App code (not recipes) needs the contributor agreement in `CLA.md`. The agreement is a draft that a lawyer has not reviewed yet. It lets the project license contributions under more than one license, which keeps a commercial option open later.
