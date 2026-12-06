# Piton desktop (ZGX)

Piton uses the upstream [ZGX](https://github.com/zeronsh/zgx) Rust host and Luau UI. This directory remains a separate Cargo workspace so ZGX's winit/wgpu/accessibility patches do not affect the engine workspace. Internal package names remain `zeron-zgx`; the executable is `piton-zgx`.

Starting with 1.0.1, release CI builds macOS arm64 and Android arm64. OSS hosts the macOS DMG and app archive. The Android GitHub Actions artifact contains the signed APK. The 0.3.24 release also shipped Windows x64. See [build requirements and results](../../docs/piton/BUILD.md), [implementation history](../../docs/piton/IMPLEMENTATION.md), and [release scope](../../docs/piton/PLAN.md).

## Running it

No Piton account is required. New installations open local Provider setup and then the workspace. **Settings → Link** connects your own HTTPS endpoint using a key stored in a private local JSON file under the Piton data directory. Both release and development builds have no official Zeron endpoint or product sign-in client.

- Release (`--features beta`): `~/.piton`, IPC 28654, `com.dcdyouget.piton`.
- Development: `~/.piton-staging`, IPC 28871, `com.dcdyouget.piton.staging`.
- Desktop state and template trust: `<data>/desktop/`.
- Provider OAuth remains independent. Link changes stop and restart an idle engine; active work prevents a change.

```sh
# At repository root; never reuses an upstream helper.
cargo build -p zeron --bin piton-engine
# This script sets the checked local Zig/Ghostty/CMake paths when installed.
bash scripts/build-piton-macos.sh
bash scripts/package-piton-macos.sh
```

For a development window after dependencies are prepared:

```sh
cd apps/zgx
cargo run --bin piton-zgx -- main
cargo run --bin piton-zgx -- onboarding
cargo run --bin piton-zgx -- gallery --inspect
```

`PITON_ZGX_ENGINE_BIN`, `PITON_ZGX_ENGINE_DATA`, `PITON_ZGX_ENGINE_PORT`, and `PITON_ZGX_ENGINE_SPAWN=0` control the development engine. Packaged builds use `PITON_DATA_DIR` and `PITON_IPC_PORT`. Upstream data roots, aliases and known upstream IPC ports are refused. `PITON_ZGX_MOCK=1` exposes the test agent; it does not authenticate the cloud. Applications never use `ZERON_*` overrides.

ZGX source is pinned in Cargo.toml/Cargo.lock. On macOS, terminal rendering requires Zig 0.16 and builds Ghostty once. Build caches stay under this checkout's `.local/` when using the provided build scripts. Do not use the former upstream staging/production or release instructions.

## Source and design conventions

The sections below retain the upstream UI authoring conventions. `zeron.*` design tokens and the `zeron` plugin SDK remain internal compatibility interfaces; user-facing names and application-owned paths use Piton.

## Layout

```
ui/
  .luaurc            strict mode; aliases @ds, @screens
  app.luau           the main window: lint on, ds.setup(), the screen
  gallery.luau       every ds component in both themes: work on it here first
  intro.luau         the onboarding intro (zgx's agents_intro): art, outside the ds;
                     its exit decodes setup's first screen into the real window
  consent.luau       isolated plugin permission consent window
  template_consent.luau  isolated consent window for keeping/installing templates
  locales/           ICU MessageFormat catalogs (en.json, zh-Hans.json)
  templates/         built-in template overlays (piton-v2/)
  ds/                the design system: the only place values live
    init.luau        what screens import: Text, Button, Surface, Mark, Steps, setup…
    tokens.luau      app tokens (zeron.*), declared in standard tokens; loads themes
    themes/          piton-dark.json, piton-light.json (restyle in place as saved)
    palettes.luau    applies chosen light/dark themes over any active template
    text.luau        type styles × tones (ui.variants)
    button.luau      primary / secondary / ghost / accent × sm / md / lg
    surface.luau     plain / raised / sunken / overlay; interactive; selected
    mark.luau        a harness mark on its tile
    steps.luau       progress dots
    decode.luau      a screen decoding out of characters (layer shader): transitions
    onboarding_frame.luau  setup's window and its steps (ds.Onboarding: Frame,
                     Step and its footer pills, Form)
    card_wall.luau   columns of member cards drifting beside a screen's words
  screens/
    onboarding/      init.luau (the steps in ds.Onboarding.Frame), state.luau,
                     actions.luau, one module per step: signin first
    shell/           the main window: init.luau (the frame), route.luau (where
                     it is: ui.router, the project, session and device open),
                     sidebar.luau (ds.Sidebar on @account/sessions), page.luau
                     (the routed page, cards, split chats), split.luau,
                     title_bar.luau, palette.luau, settings.luau, appearance.luau
    chat/            home.luau (new chat), session.luau, composer.luau, store.luau,
                     lanes.luau, dictation.luau, appshots.luau
    files/           the session page's files (Pane { project, session }):
                     workspace.luau, api.luau (src/files.rs's calls)
    panel/           the companion panel: terminal.luau, browser.luau, previews.luau,
                     home.luau
    plugins/         Settings → Plugins UI (never overridden by templates)
    templates/       Settings → Templates UI (never overridden by templates)
    themes/          Settings → Themes UI
    settings/        Settings' pages (General, Appearance, Notifications, Files,
                     Profile, Providers, Devices, Members, Cloud, Billing, Voice,
                     Appshots, Shortcuts, Archived, About & updates, …)
  assets/            art, icons (paths resolve from ui/)
plugins-builtin/     built-in plugins shipped with the app (git, github, parallax-scenes)
plugins-dev/         example plugins and staging rig
fonts/               Instrument Serif (Geist comes from apps/ios/Piton/Fonts)
```

## The design system's rules

zgx's design guide has three layers, and this follows them:

1. **Values live in the theme.** Colours, type, radii and spacing are
   tokens: the standard ones (`$text.secondary`, `$space.3`, `$radius.lg`) set
   by `themes/*.json`, and Piton's own under `zeron.*`, declared in
   `tokens.luau` in terms of standard ones so any theme styles them. To try a
   palette, edit the JSON; every window restyles without reloading scripts.
2. **Components turn tokens into styles** with `ui.variants` (shadcn's
   `cva`): one recipe per component, its axes typed. Axes chosen by a state or
   function (`selected = function() … end`) restyle in Rust without calling
   the script.
3. **Spacing is a scale.** Every padding, margin and gap is a step of
   `space.1`–`space.8` (4, 8, 12, 16, 24, 32, 48, 64), written out in both
   theme files, or one of two half-steps for controls: `zeron.space.hair` (2)
   and `zeron.space.snug` (10). Fixed geometry, like a title bar's height or
   where a control sits beside the traffic lights, is a named constant, not a
   spacing token.
4. **The lint keeps screens honest.** Entries call `ui.theme.strict("warn")`
   first. A hard-coded colour, spacing, radius, type size or shadow in a
   screen warns and names the token to use. `ui.raw(value, "why")` is the
   greppable escape hatch. `ZGX_DESIGN_LINT=error` makes the lint fail.
5. **Corners are concentric. No exceptions.** Anything inside a rounded
   container, its hover wash and selection included, takes the container's
   radius less the inset between them, so the two curves run parallel: a 16
   corner with 4 of inset holds a 12 corner, and a pill's contents are pills.
   Never a fixed radius inside a rounded parent. This holds for what follows
   the container's edge (washes, rows, thumbs, controls in a bar), and there
   an inset at or past the radius means square. A button standing well inside
   a card or dialog keeps its own corner. Work it out from the tokens, so it
   holds when a radius changes, and check every state, not only the one at
   rest. `control.nest` and `control.contain` do this.
6. **A container's inset is even.** A bar, pill, group or card holding
   controls leaves the same room on all four sides of them, measured from the
   controls' boxes, so the top and bottom never read tighter than the sides.
   It's one value, not `px` and `py`. Words inside a button are not this:
   a button's own label keeps its wider side padding.
7. **Data changes in place; never rebuild for it.** The interface is built
   once and follows its states, so new data reaches only what shows it.
   A list is a keyed `ui.each` (`(item, i, row)` when its items change),
   its rows staying their items' as others come and go. A value that
   changes is read through a function or a state bound to the prop that
   shows it. `ui.presence` and `ui.switch` are for real swaps (loading,
   empty, failed, found; one page to another), keyed by which kind shows,
   never by the data: a key built from data (`table.concat` of ids, a
   count, a name) makes the whole part again for every change, losing its
   focus, its scroll and its place in the flow. Where zgx fixes a prop
   when a node is made (a textarea's `highlight`, a popover's `placement`),
   key by that alone and say why. `zgx lint` doesn't catch this; the
   tests in `ui/tests/*_in_place.test.luau` do, by node identity.

Screens import only from `@ds` plus zgx's layout primitives
(`ui.column`, `ui.row`, `ui.presence`…). Anything a second screen would want
moves into `ds/`, and into the gallery, before it is used.

Glass uses one wash for hover, pressed and selected; selection adds only a
ring, never a drop shadow. The dark window is a #080808 scrim at 90% over the
under-window blur.

## Patterns

What every chat's code follows, scripts and host alike (from the Nov 1
audit; each line names the mistake it keeps out):

- **Props take functions.** A ds prop that can change accepts a value, a
  state or a function (`control.Live<T>`) and reads it through
  `control.value(p)` inside the binding that shows it, so it follows. Pages
  pass a function (`disabled = function() return not admin:get() end`),
  never a `:peek()` taken once, and never wrap a component in a
  `presence` just to refresh a prop. A ds prop that only takes a value is a
  bug to fix in ds, not to work around in the page.
- **Lists from Rust change per entry.** The host publishes what changed: one
  entry (`set_key` on its key or index), not the whole list again, and
  builds Luau values only for that. Streaming a reply touches its one part.
  A whole-list republish costs every row's bindings on every change, and a
  long list of large values fragments the heap.
- **No file, network or process work on the UI thread.** Reading or
  hashing files, spawning a process and waiting on it, and HTTP all go on a
  thread. The answer comes back through an async action's future or
  `zgx::task::latest`.
- **No polling.** Wait on the event: `poll()` on a socket and a wake pipe
  (`engine/rpc.rs`), kqueue (`plugins/file_events.rs`), an engine watch,
  `zgx::task::latest`. A timer is for a deadline someone sees (the next
  stale state, a toast), set for that moment, not a loop checking.
- **Timers belong to what makes them.** `ui.after`/`ui.every` made in an
  effect run are cancelled when it runs again (zgx's "What owns what").
  Start them in an effect or a handler, never in a computed, and never rely
  on one surviving a rerun to clear a flag.
- **A reload changes nothing.** Building must not call the engine or start
  motion except behind keyed state (`visits.once`, `ui.state` flags), since
  a hot reload builds everything again (`tests/reload.rs`).

## Experimenting

- **A component:** run the gallery, edit `ds/*.luau` or a theme file, and
  save. Both themes update side by side.
- **A step:** `PITON_ZGX_STEP=<step> … onboarding`. The step is kept across
  saves, so edit its module and watch it change in place.
- **A variant of a component:** add an option to its recipe's axis, try it in
  the gallery, then keep it or delete it.
- **Agents:** `--inspect`, then `zgx inspect tree`, `zgx inspect snapshot`,
  `zgx inspect click '"Continue"'`, or `claude mcp add zgx -- zgx inspect mcp`.
  Install the CLI with `cargo install --git https://github.com/zeronsh/zgx
  zgx-script --bin zgx --features inspect`.
- **Checks:** `zgx lint ui` (performance rules) and `zgx check ui` (types, needs
  luau-lsp).

## The intro's hand-off

Taking "Get started" opens setup's window (680 by 500, fixed) under the
scene, at a rect the intro picks (`prepare`, staged while only the drift
moves). The scene is opaque there, so the window's first frame and macOS's
open animation stay hidden. The intro draws setup's first screen, sign-in,
over that rect: the same `@screens/onboarding` module in the same theme.
The moment is built round sign-in's member card:

- A still picture of the scene, taken at the click, closes onto the
  window's rounded rect through characters from the screen's edges inward
  (`decode.collapse`): the sunrise's light ends at the window's edge.
- Sign-in decodes out of the same characters from its card outward
  (`decode.shader`, opened off-centre, `decode.full`): the card's sky is
  drawn in them, so the sea's glyphs settle into the card first.
- "Your agents, anywhere.", "Get started" (ds.Onboarding.WayIn, the
  forward pill in glass) and the agents are in that picture too (it is the
  window as last shown, `snapshot`), so the live ones stop drawing as it
  stands in, and they go with it: with the closing front, or under the
  screen decoding over them. Kept live and moving, they left the picture's
  copies doubled behind them.
- The decoded screen fades onto the real window, which shows the same
  pixels: while the host's `onboarding.arrived` is false, setup holds its
  card wall at its start and its frame opaque, and the cards' art drifts by
  the clock, so both copies are on one frame. The host sets it at `done`:
  the card catches the light once, the wall starts drifting and a frosted
  window clears to its glass.

The collapse runs on a still picture, never on the live scene: a layer
shader over the live scene would push it through an offscreen layer every
frame, resampling its characters off their grid. While it waits, the scene
keeps drifting: the camera, each cloud bank, and the breathing edge of
characters. The intro window is capped at 60 fps. Tune the screen's decode
in the gallery's DECODE section (scrub or Play).

Devtools serve one window a process: the intro keeps them, so run
`onboarding` to inspect setup. The intro overlay only draws on the Space
it opened on. From a fullscreen app it is covered and waits; zgx's
`covers_display` window doesn't join the active Space yet.

## Plugins and templates

**A plugin is a folder in the engine's data dir:** `<data>/plugins/<id>/`, with its `piton-plugin.json`, `init.luau` and files. Dropping one in installs it.

**The engine decides what loads** (`crates/engine/src/plugins`):
- It checks each plugin's signature against the account that owns the key. Every device has its own ed25519 key, registered to the account on the edge.
- It keeps what you allowed.
- It copies each plugin it may run into a snapshot that never changes.

**The app loads only those snapshots** (`src/plugins`):
- Each gets the zgx grants its permissions map to (`src/plugins/grants.rs`).
- Plugins place nodes by selector (`#id`, `.class`, a role and name). The elements are mapped in `src/plugins/elements.rs`, which agents read through `describe_elements`.
- What a plugin reads of Piton comes as ids where it's placed, plus records the app keeps for it alone, holding only what its grants allow (`src/plugins/records.rs`): `sessions.read`, `messages.read`, `profile.read`, `account.email` and `files.read`.
- An edit never runs before the engine has checked it again. Your own plugins are re-signed as they're saved, so they reload at once.
- Allowing happens in a window of its own with no plugins (`ui/consent.luau`).

**Templates are whole interfaces**, like WordPress themes. Each is a folder, `<data>/templates/<id>/`, holding `piton-template.json` and any part of Piton's UI (`app.luau`, `screens/`, `ds/`, `assets/`…). A file it leaves out is Piton's own.
- One template is in use at a time. The default, "Piton v3" (id `piton`), is always there. "Piton v2" (id `piton-v2`), the single-page layout from before v3, is Piton's too: its files are `ui/templates/piton-v2/`, installed into `<data>/templates/piton-v2/` and kept current with each version, built in and trusted only while exactly as this build wrote it (`src/plugins/official.rs`). A test fails when a default file v2 replaces changes, until v2's copy is brought in step (`zeron_v2_is_in_step_with_the_default`).
- Settings → Templates lists them as Plugins lists plugins: Installed (the default and Piton v2, built in, first) and Yours, a row each with Use and a ⋯ menu (its folder, Duplicate, Delete), and New template (a copy of Piton's own).
- One is out of date when it was made for another version of Piton: its manifest's `zeron_version` against this build's (the root workspace's version, which `build.rs` hands zgx as `PITON_VERSION`). A save to Piton's own while developing never makes one out of date; `template_status` still names the files whose Piton original changed.
- Agents make and change them through Piton's MCP server: `list_templates`, `create_template`, `use_template`, `template_status`, `delete_template` and `describe_app`.

**Themes are colours, apart from templates** (`src/themes.rs`, `ui/screens/themes/`, `ui/ds/palettes.luau`).
- Settings → Themes lists Piton's built-in themes (crates/theme: each family's light and dark together, any other variant alone), each template's own `theme.luau` (read as data), and VS Code themes you import (a `.json` or an extension's folder, by Import theme or dropped on the page; rename and remove). Settings → Appearance has a quick pick for each scheme.
- You choose one theme for light and one for dark, kept in `<data>/theme-choice.json`. `ds/palettes` wears them as the window's two themes (`theme-light`, `theme-dark`) over whichever template runs. A scheme with nothing chosen wears the running template's own theme, else Piton's.
- A theme is data, so it needs no consent and can't run code.
- The catalogue (what's listed, the library, the choice, palettes and what the window moves to keep them legible) is `zeron_theme::catalog`, shared with the engine. Agents read, make, change, delete and wear themes with Piton's MCP tools (`list_themes`, `get_theme`, `create_theme`, `update_theme`, `delete_theme`, `use_theme`; guide: `docs/themes.md`). The engine tells the window after each change (`WatchThemes`), and the window reads the files again: a theme changed while it's worn restyles in place.
- Built-in themes were templates once (`theme-<key>`). Each launch moves anyone on one to the default template with that theme chosen, and deletes only the folders shaped exactly as Piton wrote them (`src/plugins/retired_themes.rs`).

**How the window runs one** (`src/plugins/live.rs`):
- The main window always runs from `<data>/templates/.live/`: Piton's own (`.piton/`, copied from `ui/`) with the template in use laid over it.
- Switching, or saving a template's file, rewrites only the files that differ, and the window reloads in place. A module's state is kept wherever both have the file.
- These are never a template's: `screens/plugins/`, `screens/templates/`, `account/`, `.luaurc`, and the consent window, which always runs from `ui/`.
- The main window's errors and devtools sources name `.live/…` files. Other windows, and `zgx test ui`, still run `ui/`.

**When a template fails:**
- A file that fails (at load, at build or later) falls back to Piton's own for that module alone, with one notice.
- If its `app.luau` fails, the whole window goes back to Piton's own and the template shows as broken.
- Saving the file again retries it.
- **The way back from any template:** View → **Use Piton v3** (the host's own menu item, which no template can remove; on Windows and Linux, which have no menu bar, it's "Use Piton v3" in the command palette, and Revert in a preview's toast), `piton template use zeron`, or launching with `--piton-template`.

**Plugins layer on whatever template is in use.** One that aims at an element the template dropped (its id or class) says "Not shown in this template" on the Plugins page. That check is static: only literal selectors are seen. A placed node that needs what its place doesn't give draws nothing, and its row says why.

**When a plugin fails** (at load, at build, or later), Piton goes on without it, with the window's state kept (`src/plugins/recovery.rs`).

**Examples and how to write one:** `plugins-dev/README.md`. A staging rig of three engines is in `plugins-dev/rig/`.

```sh
piton plugin new my-plugin          # yours, signed; edit init.luau and it reloads
piton plugin sign <id-or-path>      # sign one you wrote as yours
piton plugin verify <path>          # who made it, and whether it changed
PITON_ZGX_REVIEW=<id> …  main       # (dev) that plugin's consent window at launch, with devtools
PITON_ZGX_PLUGIN_LOG=1 …            # (dev) tool calls and answers
piton template list|use <id>|create <id> [--from F]|status <id>|delete <id>
```

## Packaging and updates

Installed macOS arm64 packages check the Piton stable catalog. Open **Settings → About & updates** or choose **Check for Updates…** from the application menu. Download the offered version and choose **Restart to update** after active chats, commands and terminals finish. Development builds use manual installation. Settings → Providers checks the versions of locally installed CLIs. Install and upgrade those CLIs with their own installers.
