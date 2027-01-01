# Native window test: Slint 1.19.1

Windows 10 (19045), 1280x800, release build, three runs each, medians. Raw runs: `.agent-logs/native-bench.log`.
Memory and CPU are read 20 s after the first map. Other builds ran on the PC at the same time.

## Measured

| | software, generated | femtovg, generated | software, D: | femtovg, D: |
| --- | --- | --- | --- | --- |
| Items / tiles | 3,948 / 2,204 | same | 819,000 / 1,851 | same |
| Private working set | **10.4 MB** | 42.0 MB | **61.9 MB** | 96.4 MB |
| Working set | 25.6 MB | 95.6 MB | 77.5 MB | 150.3 MB |
| Peak working set | 25.7 MB | 96.4 MB | 80.4 MB | 150.3 MB |
| CPU, last 10 s (one core) | 0% (one run 2.5%) | 1.6% (0 to 3) | 0% | 0% |
| Process start to first map | 165 ms | 969 ms | 2.1 s | 2.6 s |

- The D: times include the folder-walk scan (2.0 to 4.1 s, files cached). The first, uncached run took 25.6 s.
- The index costs about 52 MB of the D: figure.
- GPU memory used by femtovg is not counted.
- One exe, 13.2 MB, holding both renderers.

**Moving the window** (the program moved itself with `SetWindowPos` for 5 s; this is not a hand drag): software median 0.57 ms per move, worst 22 ms, 1.9% CPU. femtovg 0.66 ms, worst 3.8 ms, 2.5% CPU. The title bar uses `WindowMoveArea`, which hands the drag to Windows.

Pictures: `shot.png` (femtovg, D:), `shot-software.png`. They show real folder names from D:, so check before committing them.

## Looks

Judged from the pictures.

As good as a web page: the multi-color gradient, translucent rounded top bar and panel, soft shadows, text, rounded shaded tiles. The two renderers' pictures are hard to tell apart.

Not as good or not done:

- The translucency shows only our gradient. Nothing blurs what is behind it.
- The smallest tiles read as dots.
- The side panel's figures are fixed sample text.
- No animation, and no melt or zoom, was built or measured.
- Hover, click, right-click and resize are written but were not exercised by hand.

**Blurred desktop (acrylic).** Slint has no property for it. Not tried. The likely route is a see-through window background, the window handle from the `unstable-winit-030` feature, and a Windows call. Windows 11 has a documented one (`DwmSetWindowAttribute`, system backdrop). This PC's Windows 10 has only an undocumented one.

## Our screens (guesses, relative effort)

| Screen | Effort | Why |
| --- | --- | --- |
| Findings panel, safe cleanups | Small | Lists and buttons |
| History, hidden folders, first run, connect Claude | Small | Lists and text |
| Accent and theme setting | Small | A global color the UI reads |
| What grew | Small to medium | Bars are simple shapes |
| Cart and delete progress | Medium | State and animation |
| Search | Medium | Text input exists; results and map filtering are ours |
| Map: selection, zoom, melt, keyboard | Large | All drawn by us into one image |
| Claude chat in a side panel | Large | Streaming formatted text has no ready widget that we checked |

Wiring the existing app logic to the new UI would be a further medium-to-large job.

## Screen reader and keyboard

From Slint's source and built-in documentation, **not tested here**:

- The winit backend exposes the UI to screen readers through AccessKit (`accessibility` feature, on here).
- Elements take `accessible-role`, `accessible-label` and actions. Standard widgets set these; our own shapes need them written.
- Tab and Shift+Tab move focus. Custom controls need a `FocusScope` to take it.

In this prototype only the window buttons take keyboard focus. The map is one image, so it is silent and mouse-only; per-tile access would have to be added by us.

## Guesses

- Software drawing is the better default for memory. Its cost while animating or resizing at large or 4K sizes is not measured and could be high.
- A hand drag should behave like the measured moves, since Windows moves the finished picture. Whether Slint's timers pause during a drag was not checked.
