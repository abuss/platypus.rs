# Roadmap

Working order for open issues, derived from the 2026-12 audit against the Go
port (`abuss/platypus`). Several new features came from porting Go-side
features that `platypus` was missing (issues #103–#109). Sizes are rough PR
effort: S ≈ one PR, M ≈ two-to-three PRs, L ≈ epic.

Maintenance note: #93 and #96 were partly satisfied by the contextual-Esc and
destructive-feedback doc/fix PRs (#100, #101). Trim their scope to the
remaining live status hints before starting.

## Wave 1 — Quick wins (weeks 1–2)

| # | Feature | P | Size | Notes |
|---|---------|---|------|-------|
| #104 | Toast notifications | P1 | S | Small ratatui overlay layer. Also the missing feedback mechanism for #96 — land this first. |
| #96  | Destructive-action feedback + undo | P1 | S–M | After #104: summary + toast + one-undo-step messaging for close-buffer, replace-all, bulk edits. |
| #93 + #94 | Contextual Esc hints & jump-navigation discovery | P1 | S–M | One PR: live status hints (`Esc: clear selection`, `jump back` affordance) + palette wording. |

## Wave 2 — Completion story (weeks 2–4)

| # | Feature | P | Size | Notes |
|---|---------|---|------|-------|
| #103 | Completion while typing (`typing`/`dot` modes) | P1 | S | Popup/filter/re-request exist; add insert-path trigger + one config key. |
| #78  | Multi-location picker (`g d` etc.) | P1 | S–M | Reuse the fuzzy picker overlay; replaces "first + count". Last big piece of LSP phase 2 (#10). |
| #77  | Snippet tab-stops | P2 | M | Completes #103: `lsp/snippet.rs` currently strips stops; parse, navigate Tab/Shift-Tab, highlight active stop. |

## Wave 3 — Platform & polish (weeks 4–6)

| # | Feature | P | Size | Notes |
|---|---------|---|------|-------|
| #107 | Self-update / update check | P2 | S–M | GitHub releases + sha256 verify + binary replace; config-gated, once-per-session. |
| #109 | Replace glow for markdown preview | P2 | M | In-process pulldown-cmark → themed buffer spans; drop the external-binary dependency. |

## Wave 4 — UI epics (scoped per wave, pick by dogfooding pain)

| # | Feature | P | Size | Notes |
|---|---------|---|------|-------|
| #105 | Clickable menu bar + dropdowns | P2 | L | TOML menu defs + row-0 hit testing; partially covered by the palette already. |
| #106 | Settings panel + keybinding recorder | P2 | L | Schema, ~40 bindable commands and `key_debug` exist; UI on top. Do after #105 if mouse-first UX proves out. |
| #108 | Image/media preview | P2 | L | `image` + `resvg` block-grid renderer; sixel/kitty output later. |

## Deferred (unchanged priorities)

- #80 Auto-download LSP servers (P2) — easier after the LSP cluster lands.
- #3 Inline AI assistant (P2), #79 Incremental sync (P3), #16 Split panes
  (P3), #14 Bookmarks (P3), #8 Multiline cursor polish (P3), #17 Lua plugins
  (P3).

## Explicitly not planned

Nothing new since `FEATURES.md` "cut outright" — conflict-resolution UI and
live-replace preview stay cut.
