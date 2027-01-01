# Space Saver

Space Saver is a Windows disk cleaner for developers. It shows your disk as a treemap, and it finds caches and build folders that can go.

It also has a built-in MCP server, so Claude Code can look at the same disk data you see and suggest cleanups. You approve anything that is not a built-in cache.

This is an early version. Expect rough edges. Scan speed and size totals are still being checked against WizTree.

![Disk map and findings](docs/images/map.png)

*Screenshots show a made-up disk.*

[Watch the 50 second launch video](https://github.com/codewithpom/space-saver/releases/download/v0.1.0/space-saver-launch.mp4)

### Ask Claude, then approve

![Claude answering what is safe to clean](docs/images/claude.png)

### Real glass

The window uses Windows acrylic, so your desktop shows through it.

![The glass window over a colorful desktop](docs/images/glass.png)

### Six looks, or your own color

![The six looks](docs/images/looks.png)

## How light it is

Measured on one 4-core Windows 10 PC.

| | |
|---|---|
| Installer | 4.4 MB |
| CPU when idle | 0.1% of one core |
| Private memory, minimized | about 76 MB |
| Private memory, in active use | about 180 to 300 MB |

Deletes run on up to four threads: 20x faster than one thread in a 6,000-file test, and about 1.2x to 1.75x faster than an ordinary delete.

## Install

Download the installer from this repository's Releases page. It is not signed yet, so Windows will warn you; compare the SHA-256 in the release notes with your download.

## Safe, Review, and Protected

Every cleanup item has a tier.

- **Safe**: built-in caches that rebuild themselves, such as npm, pip, and uv caches and old temporary files. They are removed for good, with no approval step. Claude can start a Safe cleanup when asked.
- **Review**: everything else, such as `node_modules`, `target` folders, and package downloads. Anyone can suggest them. Only you can approve them, in the app. They go to the Recycle Bin.
- **Protected**: Windows, Program Files, the page file, `.git`, `.ssh`, credential and browser profile data, and Space Saver's own data. Nothing removes these.

Claude cannot make an item Safe. Only built-in recipes can be Safe. Recipes you add yourself are always Review.

The Recycle Bin does not free space until it is emptied. The app therefore shows two numbers: **Freed** and **Waiting in Recycle Bin**. "Free this space now" permanently removes only the items this app recycled, after you confirm.

## Building

You need Rust (version 1.88 or newer, as set in `Cargo.toml`) and Node.js with npm.

```
cd ui
npm ci
cd ..
cargo test --workspace
powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
```

The script builds `space-saver-helper.exe` in release mode, then builds the installer. It prints the installer's path, size, and SHA-256.

## Connecting Claude Code

Space Saver's MCP server starts with `space-saver.exe mcp`. To add it for all your projects, run this, with the real folder in place of `<path>`:

```
claude mcp add --scope user space-saver -- "<path>\space-saver.exe" mcp
```

Other MCP clients can use the same command.

### MCP tools

| Tool | What it returns | Changes anything? |
| --- | --- | --- |
| `disk_overview` | Drives, free space, scan age, and the reclaimable total | No |
| `top_items` | The largest files or folders under a path | No |
| `search` | Matches by name, type, size, or age | No |
| `explain_path` | Size, last change, matching recipe, tier, and what depends on it if known | No |
| `find_junk` | Findings grouped by recipe | No |
| `what_grew` | Folders that gained space between two snapshots | No |
| `propose_cleanup` | Adds paths with a reason for each to the cart | Cart only |
| `clean_safe` | Runs Safe recipes by ID and returns the measured space freed | **Yes** |
| `cleanup_status` | What you approved, what you declined, and what was freed | No |

Results are capped at 50 rows by default, with a cursor for more. Each result shows when the scan was done. `clean_safe` takes recipe IDs, never paths. The MCP server has no approve tool, and `clean_safe` runs only Safe recipes.

You can list folders to hide from Claude.

## Privacy

Space Saver does not send data over the network. Its own code makes no network requests.

When an AI client is connected, the file and folder names it asks for go to that client and its provider.

## Admin rights

Scanning with admin rights starts `space-saver-helper.exe` after one Windows permission prompt per app session. The helper reads the disk's file table (MFT) and change journal. It cannot delete or write files. It accepts only a fixed set of read commands, and it exits when the app closes.

The app itself runs as you, and it is the only part that deletes. A bug or a bad suggestion therefore cannot remove anything you could not remove yourself.

Without admin rights, the app scans with a normal folder walk. That is slower, and it may miss folders. The app says so.

## Limits

- Claude Code has its own shell. It can delete files without this app, subject to Claude Code's own permissions. Space Saver's protections cover only cleanup done through the app.
- The installer is not signed yet, so Windows will warn you during install.
- Sizes are allocated sizes, the space actually used on disk. A hard-linked file counts once. Removing one path may free nothing if another link remains.
- Files that live only in the cloud, such as OneDrive files not stored locally, use no local space.
- Snapshots are saved at most once a day, and only while the app is open.
- Windows only. macOS and Linux are not supported.

## License

Space Saver is licensed under GPL-3.0-only. See `LICENSE`.

Recipes in `recipes/` are MIT, see `recipes/LICENSE`. Vendored code from mathom is MIT, see `THIRD_PARTY.md`.

To contribute app code, read `CONTRIBUTING.md` and `CLA.md`. The CLA is a draft that has not been reviewed by a lawyer.
