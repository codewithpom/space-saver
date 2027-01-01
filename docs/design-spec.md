# space-saver: design spec

Status: draft for review, 2027-01-01. `space-saver` is a working name.

## 1. Summary

A Windows disk cleaner for developers. It reads the NTFS Master File Table (MFT) directly, so a whole-drive scan is fast. It shows the disk as a treemap under a floating glass panel, and it has a built-in MCP server so Claude Code can investigate the same live data the person is looking at.

Fast scanning already exists, and so do MCP wrappers around WizTree. What this app adds is the shared view: Claude suggests a cleanup, those tiles light up, the person approves, and the space comes back.

### The problem, from a real cleanup

On 2026-12-28, Claude cleaned this C: drive by launching WizTree with admin rights, exporting a 202 MB CSV covering 1,117,631 files, and writing a script to parse it. It freed 3.3 GB. Free space later fell from 16.1 GB to 12.7 GB and the cause was never confirmed. The app should replace the export and parsing with one tool call, and make the "where did it go?" question answerable.

### Decisions made

| Decision | Choice |
| --- | --- |
| Claude's delete power | Tiered: known-safe caches clean without approval, everything else needs approval |
| Audience for v1 | Developers, open source |
| First screen | Hybrid: full-window treemap with a floating findings panel |
| Later | A version for everyone, then possibly pricing |

### Not in v1

- Registry cleaning, "PC booster", RAM cleaning. Not planned at all.
- Built-in chat or API key handling. Claude Code does that job.
- macOS and Linux.
- Accounts, billing, license keys, telemetry.
- Cleaning locations that need admin rights, such as `C:\Windows\Temp`.
- Moving folders between drives, duplicate finder, tray alerts, scheduled cleaning. These are v2.

## 2. Features in v1

1. **Scan.** MFT scan of NTFS drives. Without admin rights, or on other file systems, fall back to a normal folder walk and say that it is slower and may miss folders.
2. **Treemap.** Zoomable, whole drive, colored by how long files have gone untouched.
3. **Findings.** Junk matched by recipes, plus developer leftovers such as `node_modules`, `target`, and `.venv`, ranked by size and time since last use.
4. **Cleanup cart.** The person and Claude add items to the same list. Each shows size, reason, risk, and who added it.
5. **What grew.** Compare snapshots to show which folders gained space.
6. **History.** What was removed, when, who asked, and whether it can be restored.
7. **MCP server.** One-click connection to Claude Code. Other MCP clients can use the same command.

The app must be fully useful with no AI connected.

## 3. Architecture

```text
 Claude Code
     │ stdio (MCP)
 ┌───▼──────────────┐  named pipe   ┌──────────────────────────────┐
 │ space-saver mcp  ├──────────────►│ App (normal user)            │
 │ thin bridge      │               │  index · recipes · cart      │
 └──────────────────┘               │  cleaner · SQLite · UI       │
                                    └──────────────▲───────────────┘
                                                   │ named pipe
                                    ┌──────────────┴───────────────┐
                                    │ Scanner helper (admin)       │
                                    │  reads MFT and USN journal   │
                                    │  cannot delete or write      │
                                    └──────────────────────────────┘
```

| Part | Rights | Job |
| --- | --- | --- |
| Scanner helper | Admin, one UAC prompt per app session | Reads the MFT, then streams changes from the USN journal so the index stays current without rescanning |
| App | Normal user | Holds the index, serves the UI, and is the only part that deletes |
| MCP bridge | Normal user | Translates MCP calls to the app. Starts the app if it is closed. Holds no logic or authority |

Keeping admin rights out of the part that deletes means a bug or a bad suggestion cannot remove anything the person couldn't remove themselves.

**Pipe security.** Both pipes accept only the current user. The helper accepts only a fixed set of read commands and exits when the app does. MFT data includes names of files belonging to other accounts on the PC, so the app hides paths inside other users' profiles.

### Stack

| Need | Choice | Note |
| --- | --- | --- |
| Core | Rust | |
| MFT scan, tree, treemap layout | `mathom` crates, MIT, copied into `vendor/mathom` | Counts hard links once and reports allocated size. Speed to be proven against WizTree |
| USN journal | `ntfs-reader` 0.6.0, MIT or Apache-2.0 | Live changes only. Its public API does not give allocated size, so it can't do the scan |
| MCP | `rmcp` 3.x, the official Rust SDK, Apache-2.0 | |
| Shell | Tauri 2.x stable | Tauri 3 is still alpha |
| UI | React and TypeScript | |
| Treemap | WebGL canvas | A million files cannot be page elements. Draw only tiles large enough to see and group the rest |
| Storage | SQLite | Snapshots, history, settings |

`mathom` is the closest existing project: a working Tauri app with an MFT scanner, treemap, and Recycle Bin deletion. We reuse its scanning crates with credit, and add recipes, the cart, MCP, and growth tracking.

### Getting sizes right

- Report **allocated** size, the space actually used on disk, as the main number.
- Count a hard-linked file once. Show when removing a path frees nothing because another link remains. This matters for package caches that hard-link into projects.
- Handle compressed and sparse files and alternate data streams.
- Never follow junctions or symbolic links. Show them as links.
- Show cloud-only files (OneDrive and similar) as using no local space.
- After every cleanup, show measured free space before and after beside the estimate.

### Snapshots

v1 saves folder-level totals at most once a day, when a scan runs while the app is open. It therefore has gaps on days the app isn't opened, and the UI shows the real dates compared. Unattended daily snapshots need a scheduled admin task and are left for v2.

## 4. Cleanup safety

### Tiers

| Tier | What | Who can start it | Where it goes |
| --- | --- | --- | --- |
| **Safe** | Built-in recipes for caches that rebuild themselves: npm, uv, pip, old user temp files | The person or Claude, no approval | Removed for good |
| **Review** | Everything else, including `node_modules`, `target`, downloads, and large files | Anyone can suggest; only the person can approve, in the app | Recycle Bin |
| **Protected** | Windows, Program Files, page file, `.git`, `.ssh`, credential and browser profile data, app's own data | Nobody | Refused |

Rules:

- **Claude cannot make something Safe.** Only recipes shipped with the app can. Recipes a person adds locally are always Review.
- "No approval" means Claude may run a Safe cleanup when asked to clean up. The app never cleans by itself in the background in v1.
- First run lists the Safe recipes, and each can be switched off there or later in the Connect Claude panel.
- **There is no approve tool in MCP.** Approval exists only as a button in the app.
- Protected wins over every other rule.

### Recycle Bin

Recycling does not free space until the bin is emptied, so the app shows two numbers: **Freed** and **Waiting in Recycle Bin**. A "Free this space now" button permanently removes only the items this app recycled, after a confirmation.

Windows may permanently delete items too large for the bin. The app checks first and asks for explicit confirmation instead of letting that happen silently. For rebuildable folders with many small files, such as `node_modules`, recycling is slow, so the person can choose permanent removal for that item.

### Checks before each removal

1. Resolve the real path and check it against Protected again.
2. Confirm it is the same file or folder that was approved, using its file ID. If it changed, return it to the cart.
3. Skip anything in use and say which app is using it, where Windows can tell us.
4. Write the history entry before removing, then update it with the result.

One failed item never stops the rest. The result lists what was removed, skipped, and failed.

### Recipe format

```toml
id = "npm-cache"
name = "npm download cache"
summary = "Downloaded packages. They download again when needed."
tier = "safe"
paths = ["%LOCALAPPDATA%/npm-cache"]
command = ["npm", "cache", "clean", "--force"]
restore = "Automatic on next install"
```

- Commands run as an argument list, never through a shell.
- Use a tool's own cleanup command where the tool requires it, as uv does. If that tool isn't installed, treat the item as Review. npm and pip caches are plain folders, so the app removes them itself, in parallel and with progress.
- CI validates every recipe and runs it against a test folder tree. A change to tier `safe` needs maintainer review.

### What this does not protect against

Claude Code has its own shell. It can delete files without using this app, subject to Claude Code's own permissions. Our protections cover only cleanup done through the app, and the README must say so.

File names are untrusted text and could contain instructions aimed at an AI. Tool results mark them as data, and since MCP cannot approve anything, the worst result through this app is a bad suggestion or an unnecessary Safe cache clean.

## 5. MCP tools

| Tool | Returns | Changes anything? |
| --- | --- | --- |
| `disk_overview` | Drives, free space, scan age, reclaimable total | No |
| `top_items` | Largest files or folders under a path | No |
| `search` | Matches by name, type, size, or age | No |
| `explain_path` | Size, last use, matching recipe, tier, and what depends on it if known | No |
| `find_junk` | Findings grouped by recipe | No |
| `what_grew` | Folders that gained space between two snapshots | No |
| `propose_cleanup` | Adds paths with a reason for each to the cart | Cart only |
| `clean_safe` | Runs Safe recipes by ID and returns measured space freed | **Yes** |
| `cleanup_status` | What the person approved, declined, and what was freed | No |

- Results are ranked and capped at 50 rows by default, with a cursor for more. Claude should never need a full file list.
- Each result includes the scan time.
- `clean_safe` accepts recipe IDs, never paths.

**Connecting.** The app's "Connect Claude Code" button shows the exact command, then runs `claude mcp add --scope user` after confirmation, so it works in every project. It also offers a copyable config for other clients.

**Privacy.** The app sends nothing over the network. When an AI client is connected, the file and folder names it asks for go to that client and its provider. The connect screen says this, and people can list folders to hide from MCP.

## 6. Interface

### Main window

```text
┌──────────────────────────────────────────────────────────────┐
│ C: ▾   Users › dev › AppData       ⌕ Search        18 GB free│
│┌────────────────────┬───────────┬─────────┐ ╭──────────────╮ │
││                    │           │         │ │ 14.2 GB       │ │
││  Claude            │ Programs  │ Desktop │ │ can be freed  │ │
││                    │           │         │ │               │ │
││                    ├─────┬─────┼────┬────┤ │ Safe caches   │ │
││                    │     │     │    │    │ │ Old projects  │ │
│├──────────┬─────────┤     │     │    │    │ │ ✦ From Claude │ │
││          │         ├─────┴─────┼────┴────┤ │               │ │
││          │         │           │         │ │ [Review 9]    │ │
│└──────────┴─────────┴───────────┴─────────┘ ╰──────────────╯ │
└──────────────────────────────────────────────────────────────┘
```

Figures are placeholders. The treemap extends behind the panel so the glass has something to blur, but the panel can be collapsed and no tile is reachable only underneath it: opening the panel shifts the treemap's focus area left.

Other views: the cart opens inside the panel, while What grew and History replace the panel's contents. There is no dashboard and no separate page to navigate to.

### Visual idea: cold storage

Tile color shows **how long since the files were touched**. Recent files are deep blue. Files untouched for a year or more are pale ice. The disk visibly shows where it has frozen over, which is the question a cleanup asks. Amber means "selected for cleanup" and is used for nothing else. The map can also be colored by kind of file, which is the default; color by age is one click away.

NTFS last-access times are often unreliable, so age uses last-modified time and is labeled "last changed".

| Role | Dark | Light |
| --- | --- | --- |
| Background | `#0E1722` | `#F4F8FB` |
| Text | `#E8F0F7` | `#13212E` |
| Secondary text | `#A9BBCB` | `#43566A` |
| Amber text | `#F5B14C` | `#7A4600` |

| Tile | Color | Label color | Contrast |
| --- | --- | --- | --- |
| Changed in the last 30 days | `#27455E` | White | 10.0:1 |
| 1 to 6 months | `#35617F` | White | 6.6:1 |
| 6 to 12 months | `#8DBBD3` | `#13212E` | 7.9:1 |
| Over a year | `#CFE6F2` | `#13212E` | 12.7:1 |
| Selected for cleanup | `#F5B14C` | `#13212E` | 8.8:1 |

With an 80% panel fill, all text colors above stay over 4.5:1 on the glass, even on the least favorable tile.

### Glass rules

Apple's guidance reserves this material for controls that float above content, so **tiles are solid, not glass**. Glass appears on three things only: the top bar, the findings panel, and menus.

- Blur 24 px, saturation 1.4, 80% fill, one-pixel light edge.
- The window itself is glass: the desktop shows through, blurred, using Windows acrylic, which works on Windows 10 and 11. The app draws its own title bar.
- Text keeps 4.5:1 contrast over both a white and a black desktop.
- Turn blur off while the treemap is zooming if the frame rate drops.
- Use solid panels when Windows transparency is off or high contrast is on.

### Signature moment

On approval, amber tiles melt away, their neighbors flow into the gap, and the free-space figure climbs to the **measured** value. About 900 ms, skippable. Tiles melt only as items are actually removed, and failed items stay. Everything else moves briefly or not at all. With reduced motion on, tiles fade.

### Details

- **Type:** Segoe UI Variable, falling back to Segoe UI. Tabular numerals for sizes. Body 14 px, minimum 12 px.
- **Claude's items** carry a ✦ mark and the words "From Claude", plus its reason. Color alone never carries meaning: selected tiles also get an outline and a check.
- **Keyboard:** arrows move between tiles, Enter zooms in, Backspace goes up, Space adds to cart, Ctrl+F searches.
- **Screen readers:** the canvas has a matching tree list of the visible folders, also available to everyone as "List view".
- **Light and dark** follow Windows.
- **Buttons say what happens:** "Move 9 items to Recycle Bin", not "Clean".

### States

| State | What people see |
| --- | --- |
| First run | One screen: why admin rights are needed, with "Scan with admin rights" and "Scan without" |
| Scanning | Tiles appear as data arrives, with files read so far |
| Admin declined | Slower scan starts, with a small note and a way to switch |
| Nothing to clean | "Nothing worth cleaning." The largest folders are still listed |
| Claude working | A line in the panel naming the current request, such as "Claude is looking at AppData" |
| Scanner stopped | The map stays, marked with its age and a "Scan again" button |

## 7. Targets

These are goals to test, not measured results. Reference machine: this PC, Windows 10, 16 GB RAM, C: with about 1.1 million files.

| Measure | Target |
| --- | --- |
| MFT scan of C: | No more than twice WizTree's time on the same drive |
| Total allocated size | Within 1% of WizTree, with differences explained |
| App memory with C: loaded | Under 500 MB |
| Treemap zoom | 60 frames per second |
| MCP query | Under 200 ms |
| New file appears in the index | Within 2 seconds |

## 8. Testing

- **Scanner:** a virtual disk with known contents: hard links, sparse and compressed files, junctions, long paths, and unusual names. Compare against expected totals.
- **Cleaner:** always runs on temporary folders. Includes a junction pointing at a protected folder, a folder swapped after approval, files in use, and an item too large for the Recycle Bin.
- **Protected list:** generated path variations (short names, case, `..`, `\\?\` prefixes) must all be refused.
- **MCP:** confirm no tool can approve or remove a Review item.
- **UI:** keyboard-only pass, screen reader pass, high contrast, 200% scaling.

## 9. Build order

| # | Milestone | Done when |
| --- | --- | --- |
| 1 | Scanner test | Command-line scan of C: meets the time and size targets against WizTree |
| 2 | MCP, read-only | Claude Code answers "what's using my C: drive?" with no CSV or script |
| 3 | Treemap and glass panel | Real data, smooth zoom, all states, accessibility fallbacks |
| 4 | Recipes, cart, cleaner, history | Every safety test passes and a real cleanup matches measured free space |
| 5 | Snapshots, installer, README, demo | Someone else installs it and connects Claude Code without help |

If milestone 1 misses its targets, stop and choose between fixing `ntfs-reader`, writing a parser, or contributing to an existing project. No removal code is written before milestone 4.

## 10. License, signing, and pricing

- **App:** GPL-3.0, so nobody can ship a closed copy. All chosen libraries have compatible licenses.
- **Recipes:** MIT, so they are easy to contribute and reuse.
- **Contributor agreement:** required for app code, not recipes. It keeps the option of selling under a commercial license later.

**Conflict to know about.** SignPath Foundation offers free signing for open source, but its terms require an open source license "without commercial dual-licensing" and no proprietary components. So free signing and a commercially licensed edition do not mix.

Plan: release v1 as GPL only, publish checksums, and apply for free signing. Before selling a commercial edition, move to a paid certificate. Ask SignPath whether having a contributor agreement already affects eligibility. Until signed, Windows will warn people during install, and the README should explain that honestly.

**If pricing comes later,** scanning, the treemap, cleanup, safety features, and MCP stay free. Candidates to charge for: several PCs in one view, scheduled cleaning, long snapshot history, and team policies.

## 11. Open questions

1. **Name.** `space-saver` is generic and hard to search for. "Thaw" fits the cold-storage idea but needs a check for existing products.
2. **Contributor agreement.** Confirm it is worth the friction if pricing stays uncertain.

## Sources

- [ntfs-reader](https://docs.rs/crate/ntfs-reader/latest), [rmcp](https://github.com/modelcontextprotocol/rust-sdk/), [Tauri](https://github.com/tauri-apps/tauri), [mathom](https://github.com/gitRasheed/mathom)
- [SignPath Foundation terms](https://signpath.org/terms)
- [WizTree MCP server](https://glama.ai/mcp/servers/b6vjpjtys6)
- Apple Human Interface Guidelines: [Materials](https://developer.apple.com/design/human-interface-guidelines/materials), [Generative AI](https://developer.apple.com/design/human-interface-guidelines/generative-ai)
