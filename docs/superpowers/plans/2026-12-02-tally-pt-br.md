# Tally pt-BR Translation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show every on-screen string, menu, notice, formatted date, and domain error in Brazilian Portuguese when macOS prefers Portuguese, and in English otherwise.

**Architecture:** `tally-app/src/i18n.rs` holds a process-wide `Lang` set once at launch from `tally-platform`'s `preferred_language()`. Call sites wrap English literals in `t`/`tf`/`tn`. A static pt-BR table maps English to Portuguese. A source-scanning test keeps the table and the call sites in sync.

**Tech Stack:** Rust 2024, GPUI 0.2.2, `objc2-foundation` (already in the tree), jiff, cargo-nextest.

**Spec:** `docs/superpowers/specs/2026-12-02-tally-pt-br-design.md`

## Global Constraints

- No new third-party crates. `objc2-foundation` may be added as a direct dependency of `tally-platform` only, at the version already in `Cargo.lock` (0.3.2), with only the features needed for `NSLocale.preferredLanguages`.
- `tally-core` is unchanged and stays English.
- Capture syntax is unchanged: sigils, `today`/`tomorrow`/English weekdays, and `YYYY-MM-DD`. Shortcut glyphs (⌘↵, Esc, ⌘K) stay as they are; their descriptions are translated.
- Not translated: user data, the README and docs, `tally-mcp`, and log messages.
- Voice: natural Brazilian Portuguese, informal "você", short labels, sentence case like the English.
- A translated string may need more width. Fix any overflow by adjusting layout within the existing tokens, never by shortening the English.
- Every new `pub(crate)` item has a doc comment. `clippy::pedantic`, `nursery`, `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `todo` stay denied outside tests.
- `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, and `./scripts/check.sh` must pass.
- Prefix cargo commands with `CARGO_TARGET_DIR=/Users/bryan/Developer/tally/target`. Never launch the app.

## Review Focus

- **A user-visible literal left unwrapped**, which gives a mixed-language screen. Each conversion task ends with a grep gate over its files that lists remaining string literals passed to `.child(`, `label(`, button helpers, or notices. Each survivor must be justified in the report: a glyph, syntax, user data, or an id.
- **Placeholder mismatch**: a pt-BR `tf` template with a different `{}` count than its English key panics or garbles. Tested in Task 1 (the catalog test checks equal `{}` counts).
- **Plural edge cases**: 0, 1 and 2 in both languages. Tested in Task 1.
- **A date at a month or year boundary, or a weekday with an accent** ("terça-feira", "sábado"). Tested in Task 1.
- **A domain error variant added later without a translation**: `localized_error` matches exhaustively, with no `_` arm, so the compiler catches it. Tested in Task 2.

---

### Task 1: i18n core, language detection, dates

**Files:**
- Create: `crates/tally-app/src/i18n.rs` (+ `mod i18n;` in `main.rs`)
- Create: `crates/tally-platform/src/locale.rs` (+ `pub mod locale;` in its `lib.rs`); modify `crates/tally-platform/Cargo.toml`
- Modify: `crates/tally-app/src/main.rs` (call `i18n::init(tally_platform::locale::preferred_language())` once at startup, before any window opens)
- Modify: `crates/tally-app/src/ui/theme.rs` (the two `strftime` date formatters at ~224 and ~238 go through i18n)
- Test: `crates/tally-app/src/i18n.rs`

**Interfaces:**
- Produces:
  ```rust
  // tally-platform
  /// The first entry of NSLocale.preferredLanguages (e.g. "pt-BR"), or None.
  pub fn preferred_language() -> Option<String>

  // tally-app i18n.rs
  /// The interface language.
  #[derive(Debug, Clone, Copy, PartialEq, Eq)] pub(crate) enum Lang { En, PtBr }
  /// Maps a BCP-47 tag to a language: "pt" or "pt-*" (any case) → PtBr, else En.
  pub(crate) fn lang_for(tag: Option<&str>) -> Lang
  /// Sets the process language once; later calls are ignored.
  pub(crate) fn init(tag: Option<String>)
  /// The process language (En until init).
  pub(crate) fn lang() -> Lang
  /// Translates a fixed English string.
  pub(crate) fn t(en: &'static str) -> &'static str
  /// Translates `template` then fills each `{}` in order with `args`.
  pub(crate) fn tf(template: &'static str, args: &[&dyn std::fmt::Display]) -> String
  /// Picks the singular or plural English form, translated, and fills `{}` with `count`.
  pub(crate) fn tn(count: u64, one: &'static str, other: &'static str) -> String
  /// Same as t/tf/tn but for an explicit language (tests and the formatters use these).
  pub(crate) fn t_in(lang: Lang, en: &'static str) -> &'static str
  pub(crate) fn tn_in(lang: Lang, count: u64, one: &'static str, other: &'static str) -> String
  /// "3 Dec" / "3 dez".
  pub(crate) fn short_date(lang: Lang, date: jiff::civil::Date) -> String
  /// "Tuesday, 3 December" / "terça-feira, 3 de dezembro".
  pub(crate) fn long_date(lang: Lang, date: jiff::civil::Date) -> String
  /// The pt-BR table: (English, Portuguese) pairs, sorted by English for binary search.
  pub(crate) static PT_BR: &[(&str, &str)]
  ```
- Plural rule: English uses `one` when count == 1. pt-BR uses `one` when count is 0 or 1.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn portuguese_tags_select_pt_br()
// lang_for(Some("pt-BR")), Some("pt"), Some("PT-pt") → PtBr; Some("en-US"), Some("es"), None → En

#[test] fn untranslated_text_falls_back_to_english()
// t_in(PtBr, "zz-not-in-table") == "zz-not-in-table"; t_in(En, x) == x for every key

#[test] fn plurals_follow_each_language()
// tn_in(En, 0|1|2, "{} task", "{} tasks") == "0 tasks", "1 task", "2 tasks"
// with ("{} task","{} tasks") in PT_BR as ("{} tarefa","{} tarefas"): PtBr 0 → "0 tarefa", 1 → "1 tarefa", 2 → "2 tarefas"

#[test] fn dates_use_the_language()
// short_date(En, 2026-12-03) == "3 Dec"; short_date(PtBr, ..) == "3 dez"
// long_date(En, 2026-12-01) == "Tuesday, 1 December"; long_date(PtBr, ..) == "terça-feira, 1 de dezembro"
// long_date(PtBr, 2026-12-05) == "sábado, 5 de dezembro"; short_date(PtBr, 2027-01-01) == "1 jan"

#[test] fn catalog_matches_the_source()
// Walk every .rs file under concat!(env!("CARGO_MANIFEST_DIR"), "/src").
// Collect the first string-literal argument of every `t(`, `tf(`, and both literals of `tn(` — matched as whole identifiers
// (preceded by a non-identifier char or `i18n::`), so `set(`/`.at(` don't count — ignoring this file's tests.
// Assert: each literal is a key in PT_BR; each PT_BR key is used somewhere; PT_BR is sorted with no duplicate keys;
// each pair has the same number of "{}" placeholders.
```

- [ ] **Step 2: Run** `cargo nextest run -p tally-app i18n` → FAIL.
- [ ] **Step 3: Implement.**
  - Store the language in a `OnceLock<Lang>`.
  - `t_in` binary-searches `PT_BR`.
  - The date formatters use their own weekday and month name tables per language. Don't use jiff `strftime` for names.
  - `preferred_language` uses `objc2_foundation::NSLocale::preferredLanguages()` and its first element.
  - The starter `PT_BR` holds only the entries the tests and the converted `theme.rs` need, e.g. "{} task"/"{} tasks".
- [ ] **Step 4: Run** the full `cargo nextest run -p tally-app -p tally-platform`, plus clippy and fmt → PASS.
- [ ] **Step 5: Commit** `feat(app): i18n core with pt-BR fallback catalog and localized dates`

---

### Task 2: Localized domain errors

**Files:**
- Create: `crates/tally-app/src/i18n/errors.rs`, or a section of `i18n.rs` if that stays small
- Modify: every app site that shows a `DomainError` to the user. Find them with `grep -rn "error.to_string()\|err.to_string()\|e.to_string()\|map_err(|error| error.to_string())" crates/tally-app/src`. Keep sites that only log.
- Test: same file

**Interfaces:**
- Consumes: `t`, `tf`, `PT_BR` (Task 1).
- Produces: `pub(crate) fn localized_error(error: &DomainError) -> String`. It matches every variant with no `_` arm. Field values are formatted into `tf` templates.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn every_domain_error_has_english_text_matching_core()
// for a representative value of each variant: localized_error in En == error.to_string()
// (i18n::init is never called in tests, so lang() is En)

#[test] fn domain_errors_translate_in_pt_br()
// use an explicit-language helper `localized_error_in(Lang::PtBr, &e)`:
// EmptyTitle → non-empty, != English; TitleTooLong{graphemes:501,max:500} → contains "501" and "500"
```

- [ ] **Step 2: Run** → FAIL. **Step 3: Implement** with `localized_error_in(lang, e)` and add the PT_BR entries. Replace the user-facing call sites. **Step 4: Run** the suites, clippy and fmt → PASS.
- [ ] **Step 5: Commit** `feat(app): localized domain error messages`

---

### Task 3: Translate the shell, list, sidebar, and menus

**Files:** `crates/tally-app/src/app.rs`, `ui/task_list.rs`, `ui/sidebar.rs`, `ui/drag_preview.rs`, `ui/controls.rs`, `ui/icons.rs` (only if it holds visible text), plus `PT_BR` entries in `i18n.rs`.

**Interfaces:** Consumes `t`, `tf`, `tn` (Task 1) and `localized_error` (Task 2).

- [ ] **Step 1:** Wrap every user-visible English literal in these files: menu items, notices, placeholders, empty states, headings, buttons and counts. Use `tn` for counted nouns and `tf` for interpolation. Add each pt-BR translation.
- [ ] **Step 2: Grep gate.** List the remaining literals that look user-visible in these files:
  `grep -nE '"[A-Z][a-z][^"]*"' <files> | grep -v 't(\|tf(\|tn(\|#\[\|//\|test'`
  Write each survivor and its justification (id, glyph, syntax, test) in the report.
- [ ] **Step 3: Run** `cargo nextest run -p tally-app` (including `catalog_matches_the_source`), plus clippy and fmt → PASS.
- [ ] **Step 4: Commit** `feat(app): translate the shell, list, sidebar, and menus`

---

### Task 4: Translate the editors and overlays

**Files:** `ui/details.rs`, `ui/management.rs`, `ui/shortcuts.rs`, `ui/capture_overlay.rs`, `ui/triage.rs`, `ui/text_field.rs` (only visible placeholders), `details.rs` (draft validation messages), plus `PT_BR`.

Same steps and grep gate as Task 3. The shortcut sheet translates descriptions only; the key glyphs stay as they are. The capture overlay's syntax hints keep the sigils and English date words literally, so the translated hint text describes them in Portuguese, e.g. "use `~tomorrow` para a data".

- [ ] Steps 1–4 as in Task 3. Commit `feat(app): translate editors and overlays`

---

### Task 5: Translate Day, Focus, Waiting, Calendar, Overview, and view-model labels

**Files:** `ui/day.rs`, `ui/focus.rs`, `ui/waiting.rs`, `ui/calendar.rs`, `ui/overview.rs`, `view_model.rs` (only user-visible label builders: relative dates, counts, kind/priority/flexibility labels, status text; not test fixtures), plus `PT_BR`.

**Notes:**
- View-model tests that assert English labels keep passing, because tests run in English.
- Priority labels `P1`–`P4` stay as they are.
- Kind names (deep, reactive, admin) are translated for display only. The capture sigils `/deep`, `/reactive` and `/admin` stay.

- [ ] Steps 1–4 as in Task 3. Commit `feat(app): translate the planning screens and labels`

---

### Task 6: Docs, QA, gate

**Files:** `README.md` (a short "Language" section: follows macOS; capture syntax stays English), `docs/release-notes.md` (v10 entry), `docs/qa/v10-checklist.md`.

- [ ] **Step 1:** Update the README and release notes. **Step 2:** Write the QA checklist:
  - switch macOS to Português (Brasil), relaunch, and visit every screen, modal, menu, notice and empty state
  - look for leftover English and for overflow
  - check dates and plurals at 0, 1 and 2
  - trigger a refusal so a domain error shows
  - confirm capture still accepts `~tomorrow`
  - switch back to English and confirm everything returns
- [ ] **Step 3:** Run `./scripts/check.sh` and require exit 0. **Step 4:** Build the package without `--install`, using a temporary `target` symlink. **Step 5:** Commit `docs: pt-BR translation`. Don't push.
