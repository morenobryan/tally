# Tally visual redesign — implementation plan

Spec: `docs/superpowers/specs/2026-12-01-tally-visual-redesign.md`
Branch: `design/paper-ink`

## Slice 1 — Theme and type

- Replace the 13-field `Theme` with the full Paper & Ink token set: canvas,
  chrome, surface, hairline, text, secondary, faint, hover, selection,
  selection text, accent, danger, danger wash, P1–P4.
- `Theme::light()`, `Theme::dark()`, `Theme::for_appearance(WindowAppearance)`.
- `ThemeMode { System, Light, Dark }` with `resolve(appearance)`, `label`,
  `as_str`, `parse`.
- Typography constants: serif family, sizes, weights, row height, top strip.
- Unit tests: AA contrast for text and secondary in both schemes; mode parsing
  round-trips; unknown preference falls back to System.

Verify: `cargo nextest -p tally-app`.

## Slice 2 — Appearance preference

- `TallyApp.theme_mode`, loaded at startup from
  `~/Library/Application Support/Tally/appearance` (one word; missing or
  unreadable means System).
- Menu entries: Appearance → System / Light / Dark, with the active choice
  persisted on selection and the list window notified.
- `open_list` advertises the minimum window size and default bounds.

Verify: unit test the preference path and menu dispatch does not panic.

## Slice 3 — Window shell

- `open_list`: `appears_transparent: true`, traffic lights at (16, 14),
  background opaque, 1040 × 720 default, 760 × 560 minimum.
- Root flex row fills the window; sidebar has 40 pt top padding, content 36 pt.
- Transparent 36 pt drag strip with `WindowControlArea::Drag` on every screen
  root, so list, day, calendar, focus, overview, waiting, and triage all blend.
- Overlay and startup-error windows use the resolved theme too.

Verify: build, launch, screenshot the window, confirm no white bar and no
dead click zones in the first 36 pt.

## Slice 4 — List

- Header: uppercase kicker (date or project context), 30 pt serif title,
  secondary summary, WIP stepper restyled as quiet 24 pt controls.
- Search line: quiet inline row, accent bottom rule only while focused.
- Row: 44 pt, 16 pt leading padding, 12 pt gap, 15 pt circle check, 6 pt
  priority dot for P1/P2, 13 pt title, 12 pt meta. Selection wash + 2 pt accent
  rule with 16 pt of padding before the check (the reported fix).
- Footer hints, empty state, notices, delegate picker.

## Slice 5 — Remaining screens

Day, Calendar, Focus, Overview, Waiting, Triage, Management, Capture: serif
screen titles, the same hairlines and washes, 13/12/10 type scale, quiet
borders. No layout redesign beyond spacing and type.

## Slice 6 — Icons and packaging

- Icon family 1: four ink tally strokes crossed by a sage slash, 824 px
  squircle on 1024. Dev variant: graphite field, amber slash, amber corner band.
- `scripts/package.sh`: build release, assemble `Tally.app` (or `Tally Dev.app`
  with `--dev`), write `Info.plist`, render the `.icns`, ad-hoc sign, install to
  `/Applications` when permitted.
- Keep the release build (precompiled Metal shaders) as the install target.

## Slice 7 — QA and merge

- `cargo fmt --check`, `cargo clippy --workspace --all-targets`,
  `cargo nextest run --workspace`.
- Launch the installed app, confirm the window paints and the process stays up.
- Update README with the appearance menu and the install script.
- PR, merge, leave `main` green.
