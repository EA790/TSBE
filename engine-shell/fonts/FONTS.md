# Studio typefaces

Two OFL-licensed variable families, subset to Latin and committed so the app
never calls a font CDN at runtime — the APK has no network on first launch.

| File | Family | Axes | Source |
| --- | --- | --- | --- |
| `inter.woff2` | Inter | 100–900 (variable) | Google Fonts, retrieved 2026-12-14 |
| `jetbrains-mono.woff2` | JetBrains Mono | 100–800 (variable) | Google Fonts, retrieved 2026-12-14 |

Both are licensed under the SIL Open Font License 1.1. Inter is by Rasmus
Andersson; JetBrains Mono is by JetBrains. The licence text ships with the
upstream families at https://openfontlicense.org.

Inter carries titles (SemiBold 600), body copy (Regular 400, Medium 500) and
controls. JetBrains Mono carries code, measured numbers and the status line, so
digits stay tabular when the frame rate updates.

The previous Newsreader and Instrument Sans files were removed when the studio
moved to a single neutral type system; `studio.css` no longer declares them.
