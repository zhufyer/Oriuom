# Alnilam & Oriuom — Brand Guide

<p align="center">
  <img src="alnilam-lockup.svg" alt="Alnilam" width="420"><br>
  <img src="oriuom-lockup.svg" alt="Oriuom" width="420">
</p>

## 1. Names and meaning

| | |
|---|---|
| **Oriuom** (the browser) | From **Orion**, the constellation travellers have used to find their way in the dark, plus *-ium*, the suffix of a fundamental element. *"The basic element that shows the way."* Pronounced **OR-ee-om** / «اوریوم». |
| **Alnilam** (the engine) | **Alnilam** (Arabic *an-niẓām*, النظام, "the string of pearls") is the **middle and brightest star of Orion's belt**. The engine is the bright center that holds the product together, just as Blink sits inside Chrome and WebKit inside Safari. Pronounced **al-nee-LAHM** / «النیلام». |
| Codenames | Rigel (network stack) · Bellatrix (GPU compositor) · Betelgeuse (JS layer) · Saiph (sandbox & security), all stars of Orion. |

**Tagline:** *Light on the machine. Fast on the web.*
**Persian tagline:** «سبک برای سیستم، سریع برای وب.»
**Engine line:** *Alnilam — a bright, steady core for the web.*

## 2. Personality

- **Precise:** we state what works and what doesn't, with numbers.
- **Calm:** dark, quiet surfaces; one bright point of focus. No hype.
- **Bilingual by birth:** Persian and English are equals. RTL is never an afterthought.
- **Engineered:** memory-safe Rust, measured performance, small footprint.

Voice: short sentences, active verbs, honest status ("early preview", "not yet").
Avoid superlatives we can't measure.

## 3. Logo

| File | Use |
|---|---|
| [`alnilam-mark.svg`](alnilam-mark.svg) | Alnilam mark: a razor-sharp blade-built letter A with an arrowhead apex and a slashing diagonal cut — speed, precision, power. Transparent background; **use on dark backgrounds.** |
| [`alnilam-icon.svg`](alnilam-icon.svg) | Same A mark, frameless and transparent — raw icon for avatars, favicons and app use. |
| [`oriuom-mark.svg`](oriuom-mark.svg) | Oriuom mark: a bold letter O sliced by one clean diagonal blade-cut with lightning spike tips. The cut stands for speed and the three-stage pipeline Parse → Layout → Paint. |
| [`alnilam-lockup.svg`](alnilam-lockup.svg), [`oriuom-lockup.svg`](oriuom-lockup.svg) | Mark + wordmark, horizontal, on Night Navy. |
| [`png/`](png/) | PNG exports: marks and icons at 64/256/512 px (transparent), lockups at 1440 px wide, `favicon-32.png`. |

Rules: keep clear space of at least ¼ of the mark's width on every side; the
gradient fills are part of the mark — don't recolor, don't stretch, rotate or add
drop shadows; minimum size 24 px (mark), 120 px wide (lockup).
The diagonal cut always runs **bottom-left to top-right**.

## 4. Color palette

| Swatch | Name | Hex | Use |
|---|---|---|---|
| ![](swatches/0B1026.png) | **Night Navy** | `#0B1026` | Primary background |
| ![](swatches/141A3A.png) | **Deep Space** | `#141A3A` | Cards, surfaces |
| ![](swatches/222A55.png) | **Nebula Line** | `#222A55` | Borders, dividers |
| ![](swatches/3D7BFF.png) | **Orion Blue** | `#3D7BFF` | Primary accent, buttons, links |
| ![](swatches/7FB2FF.png) | **Alnilam Glow** | `#7FB2FF` | Highlights, glow, secondary text on dark |
| ![](swatches/9F8BFF.png) | **Belt Violet** | `#9F8BFF` | Gradient partner to Orion Blue |
| ![](swatches/F4F6FF.png) | **Star White** | `#F4F6FF` | Text on dark, the star itself |
| ![](swatches/8A93B8.png) | **Dust Grey** | `#8A93B8` | Muted text |
| ![](swatches/FFB547.png) | **Betelgeuse Amber** | `#FFB547` | Rare accent: warnings, "preview" badges |

Signature gradient: `linear-gradient(135deg, #3D7BFF, #9F8BFF)`.
Contrast: Star White on Night Navy ≈ 17:1; Alnilam Glow on Night Navy ≈ 8.7:1 (both pass WCAG AAA for body text).

## 5. Typography

| Role | Typeface | Notes |
|---|---|---|
| Persian (all weights) | **[Vazirmatn](https://github.com/rastikerdar/vazirmatn)** | Same font the engine bundles; SIL OFL 1.1 |
| Latin UI & headings | **[Inter](https://rsms.me/inter/)** | Fallback: system-ui, DejaVu Sans |
| Code, versions, numbers in tables | **[JetBrains Mono](https://www.jetbrains.com/lp/mono/)** | Fallback: DejaVu Sans Mono |

Headings: Inter 700, tight letter-spacing (-0.01em). Persian headings: Vazirmatn 700,
normal letter-spacing. Line height 1.6 for Latin body, 1.9 for Persian body.

## 6. Imagery

Dark, starry, minimal. Real engine renders (see [`../screenshots`](../screenshots))
are always labeled with the engine version that produced them.
