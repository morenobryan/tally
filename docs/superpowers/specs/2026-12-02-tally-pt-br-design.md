# Tally Brazilian Portuguese (pt-BR) — design

Status: approved in conversation, 2026-12-02 (scope: UI text only; language follows macOS).
Queue position: item 5 of the post-v6 queue (after drag to project).

## Intent

Tally's interface is English only. The person wants it in Brazilian Portuguese
when their Mac is set to Portuguese, without anything to configure, while the
typed capture syntax stays the same in every language.

## Goals

- Every string Tally draws in its windows, menus, and notices appears in
  pt-BR when macOS's preferred language is Portuguese (`pt`, `pt-BR`, or any
  `pt-*`), and in English otherwise.
- Dates Tally formats itself (weekday and month names) follow the language.
- Domain error messages shown in the app follow the language.
- A missing translation falls back to English and is caught by a test before
  merge.

## Non-goals

- Portuguese capture words. Capture and the details date fields keep
  `today`, `tomorrow`, English weekday names, and `YYYY-MM-DD`, and the sigils
  (`!p1`, `@project`, `#section`, `~`, `^`, `/to:`) are unchanged.
- An in-app language setting, or switching language without a restart.
- Other languages, though the mechanism must not make a third one hard.
- Translating the README, docs, the MCP server's output, or log messages.
- Translating user data (task titles, project names, people).

## Anti-goals

- A screen that shows a mix of English and Portuguese because a string was
  missed.
- Layout that breaks because Portuguese is longer: buttons that overflow,
  chips that wrap, or truncated labels where English fit.
- Slower startup or interaction. The language is resolved once at launch.

## Constraints

- GPUI `=0.2.2`, macOS 13 or later.
- No new third-party crates. `objc2-foundation` is already in the dependency
  tree through `objc2-app-kit`. It may become a direct dependency of
  `tally-platform` (with only the `NSLocale`/`NSArray`/`NSString` features
  needed) to read `NSLocale.preferredLanguages`.
- `tally-core` stays English and IO-free. The app translates core errors by
  matching on `DomainError` variants.
- `./scripts/check.sh` must pass.

## Approaches considered

1. **English-keyed catalog in `tally-app` (chosen).** Call sites wrap their
   English literal, `t("Save")`. A static pt-BR table maps English to
   Portuguese, and an untranslated key returns the English text. A unit test
   scans the app's source for every `t("…")`, `tf("…")`, and `tn(…)` literal
   and fails when one has no pt-BR entry, or when the table holds an entry no
   source uses. It needs little churn per call site, keeps English readable in
   the code, and makes a third language just one more table.
2. **A message-key enum with one `match` per language.** Fully
   compile-checked, but hundreds of variants and a rename at every call site.
   Rejected for churn.
3. **Fluent or a gettext crate.** Plural and grammar features Tally doesn't
   need, plus new dependencies. Rejected.

## Decisions

- **Language resolution.** At launch, `tally-platform` reads
  `NSLocale.preferredLanguages` and Tally uses the first entry: Portuguese
  (`pt`, `pt-*`) means pt-BR, anything else means English. The result is
  stored once in a process-wide `OnceLock`. Tests and any code that runs
  before it is set see English.
- **API** (in `crates/tally-app/src/i18n.rs`):
  - `t(en)` returns the translation of a fixed string.
  - `tf(en_template, args)` fills `{}` placeholders in order after
    translating the template, so translations can reorder words around the
    values only by rephrasing, not by moving them.
  - `tn(count, one, other)` picks singular/plural. pt-BR uses the singular
    for 0 and 1; English only for 1.
- **Dates.** `ui/theme.rs`'s two `strftime` formatters (`%-d %b` and
  `%A, %-d %B`) become language-aware. pt-BR uses Portuguese weekday and
  month names in the same shapes: "3 dez" and "terça-feira, 3 de dezembro".
- **Domain errors.** A `localized_error(&DomainError) -> String` in the app
  matches every variant and builds the message with `t`/`tf`. Every place the
  app shows `error.to_string()` for a domain error uses it instead.
- **Menus.** The macOS menu bar items (`MenuItem::action("Undo", …)` and
  friends) are translated too.
- **Fixed copy stays English where it is syntax:** capture sigils, date
  words, and the shortcut keys themselves (⌘↵, Esc). Their descriptions are
  translated.
- **Translation voice:** natural Brazilian Portuguese, informal "você"
  register, short labels, and sentence case to match the English.

## What is left to the builder

- The table's shape (a sorted slice with binary search, or a `match`).
- How the source-scanning test finds literals, as long as it covers every
  `.rs` file under `crates/tally-app/src`.
- Wording of each translation, within the voice above.
- Small layout adjustments where pt-BR strings are longer, kept within the
  existing Paper & Ink tokens.
