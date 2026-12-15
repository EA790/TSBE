# Phase 7 — reference prompts

The four PDFs in `uploads/` arrived corrupted: every non-ASCII byte had been
replaced with U+FFFD, so 56–66% of each file was gone and every compressed
stream failed at its first byte. No text could be recovered. What survived:
titles, fonts, and the link annotations (literal ASCII strings). Those are used
below, and anything inferred rather than read is labelled **inferred**.

| File | Recovered title | Section |
| --- | --- | --- |
| `character.PDF` | The 5-angle character sheet: prompt + prop sheet | §1 |
| `game.PDF` | 10 open source repos for building a game | §2 (written as Blender add-ons per the brief) |
| `rank.PDF` | 7 Claude skills with over a million GitHub stars | §3 |
| `10 portfolio components that hit different.pdf` | (no `/Title` entry) | §4 |

---

## 1. The 5-angle character sheet

A generator that turns one description into a consistent character seen from
five angles, plus a separate sheet of the props that character owns.

### Prompt template

```
Character sheet, five angles, stylised game art (not photoreal).

Subject: <one line: role, era, silhouette>
Palette: <three colours, low chroma except one accent>
Materials: <two or three: wool, brass, weathered leather>

Row 1, standing, same scale, same lighting, plain background:
  1. front
  2. back
  3. left profile
  4. right profile
  5. three-quarter (front-left, 35°)

Rules:
- identical proportions, costume and colour in all five views
- feet on one baseline; no perspective on views 1–4, only view 5
- no text, no logos, no watermark
```

### Prop sheet

A second sheet, same style, showing only the objects the character carries —
weapon, tool, bag, token — each at one scale with a short caption. Props are
drawn isolated on the same background so they can be cut out.

### Why five angles

Front and back fix the volume, the two profiles fix the depth of the nose, gut
and heel, and the three-quarter view is the only one that shows whether the
costume reads in motion. Four orthographic views alone hide that; five views
with one turned is the smallest set that catches a mismatch.

### Acceptance checks

- the silhouette matches between front and back (same shoulder width ±2%)
- the accent colour appears in the same places in all five views
- the prop sheet has one entry per prop named in the character line
- no photorealism: flat or two-tone shading, visible edge treatment

### Engine link

The engine does not generate images and has no external AI service, so this
sheet is produced by hand or in an image tool. What the engine does own is the
*consistency rule*: `apps/media` holds the dimension and aspect helpers used to
lay out the five views at one scale.

---

## 2. Blender add-ons

The recovered title of `game.PDF` is "10 open source repos for building a
game"; the brief lists this section as **15 Blender add-ons**. Both describe the
same pipeline stage — getting modelled, rigged and animated assets out of Blender
— so this section documents the add-ons.

**Inferred:** the PDF's own list of 15 is unrecoverable. Three names survive
from the brief: **Spring Bones**, **Disarray**, **Animax**. The table below pairs
the production roles such a list covers with a repository verified to exist, so
the section can be acted on. The three recovered names are marked.

| Role | Add-on | Link | Note |
| --- | --- | --- | --- |
| Spring bones *(recovered)* | SpringBones | <https://github.com/artellblender/springbones> | jiggle/bounce on bones without a physics bake |
| Scatter *(recovered)* | Disarray | — | commercial; no public repository found, so no link is given |
| Animation layers *(recovered)* | Animax | — | commercial; no public repository found, so no link is given |
| Game export | Blender Tools (Epic) | <https://github.com/EpicGames/BlenderTools> | UE-oriented export and validation |
| FBX for Unity | blender-to-unity-fbx-exporter | <https://github.com/EdyJ/blender-to-unity-fbx-exporter> | fixes Unity's axis convention |
| Godot export | godot-blender-exporter | <https://github.com/godotengine/godot-blender-exporter> | writes `.tscn` directly |
| Texture layers | Ucupaint | <https://github.com/ucupumar/ucupaint> | layer stack for Eevee/Cycles |
| UV cleanup | UvSquares | <https://github.com/Radivarig/UvSquares> | reshape a UV island into a grid |
| Buildings | building_tools | <https://github.com/ranjian0/building_tools> | procedural massing |
| Fluids | FLIP Fluids | <https://github.com/rlguy/Blender-FLIP-Fluids> | liquid sim |
| VRM / avatars | VRM Add-on | <https://github.com/saturday06/VRM-Addon-for-Blender> | import/export VRM |
| Source assets | SourceIO | <https://github.com/REDxEYE/SourceIO> | Source engine formats |
| GIS / terrain | BlenderGIS | <https://github.com/domlysz/BlenderGIS> | heightmaps and satellite imagery |
| City blocks | Blosm | <https://github.com/vvoovv/blosm> | OpenStreetMap import |
| Quick operators | quickmenu | <https://github.com/passivestar/quickmenu> | one-key access to common tools |

### Pipeline order that avoids rework

1. Model with real-world scale (1 unit = 1 m), apply transforms.
2. UV and bake before rigging; a UV change after skinning forces a repaint.
3. Rig, then add spring bones to cloth and hair **last** — a spring response
   depends on the final bone hierarchy.
4. Export with the target's own add-on, not a generic FBX: Unity, Godot and UE
   each disagree about axes and units.

---

## 3. Seven Claude skills

`rank.PDF` listed seven skill repositories. All seven are installed in
`.agents/skills/`; the index with every skill and repository link is
`_engine/TSBE/SKILL.md`.

| # | Skill | Repository | What it is for here |
| --- | --- | --- | --- |
| 1 | Security audit | <https://github.com/cloudflare/security-audit-skill> | threat modelling and a review pass over auth, storage and tokens |
| 2 | Anatomy | <https://github.com/wheresryan22/anatomy> | isometric explanatory SVG figures, with geometry audits |
| 3 | Matt Pocock's skills | <https://github.com/mattpocock/skills> | 40 TypeScript workflow skills: `tdd`, `code-review`, `to-spec`, `implement` |
| 4 | Hallmark | <https://github.com/Nutlope/hallmark> | catches templated-looking UI ("AI slop") before it ships |
| 5 | Impeccable | <https://github.com/pbakaus/impeccable> | design vocabulary: polish, bolder, critique, audit |
| 6 | Ponytail | <https://github.com/DietrichGebert/ponytail> | a short list of what the codebase actually needs (audit, debt, gain) |
| 7 | ECC | <https://github.com/affaan-m/ECC> | broad engineering library; pruned to 16 relevant skills |

### The broken link

`impeccable/impeccable` and `impeccable-ai/impeccable` both return 404. The
repository is **`pbakaus/impeccable`** (125k stars, "the design vocabulary for
your coding agent"); that is what is installed. Nothing else in the list needed
a substitution.

### How they are used

- **Anatomy** is 27 MB because it ships A4 PDFs of its examples. It is loaded on
  demand: `bun run _engine/TSBE/skills/run-skills.ts open anatomy`, with
  `--full` only when a figure is being built.
- **ECC** arrived with 329 skills. The 16 kept are the ones this project can
  actually use — TypeScript, React, motion, design-system, security, testing —
  and the lock file now lists only installed skills.
- **Hallmark** and **Impeccable** are both used at review time, not while
  writing: they are most useful pointed at a finished screen.

---

## 4. Ten portfolio components

Ten motion studies, one per pattern. Each is a pure function of time that emits
a display list, so the behaviour is checked headlessly rather than judged from a
GIF. Gate:

```sh
cd _engine/TSBE/portfolio && bun run run-portfolio.ts
# 10/10 components, 184 checks, 0 failing
```

### Reference links (order inferred)

Only the link order survived; only #4 is confirmed by name. The mapping below
therefore follows the PDF's link order and is **inferred** everywhere else.

| # | Component | Reference |
| --- | --- | --- |
| 1 | Dot Matrix | <https://x.com/heydamir/status/2127424162553901383> |
| 2 | Liquid Distortion | <https://motionsites.ai/?prompt=headphones> |
| 3 | Particle Morph | <https://www.bricelab.dev/> |
| 4 | Record Wall | <https://motionsites.ai/?prompt=record-wall> *(confirmed)* |
| 5 | Rift Transition | <https://x.com/designbyaron/status/2125254430681374792> |
| 6 | Floral Scramble | <https://www.instagram.com/reel/DX8hzRnI3sa/> |
| 7 | Grid Collage | <https://motionsites.ai/?prompt=vasari-vhs-hero> |
| 8 | Book Flip | <https://x.com/mrblackstudio/status/2127173531020726561> |
| 9 | Warped Grid | <https://motionsites.ai/?prompt=cabin-tour> |
| 10 | Walkthrough Zoom | <https://motionsites.ai/?prompt=oyla> |

Each prompt below is the one used to build the component, written so it can be
pasted into a fresh task. The motion rules come from `charles-ux-animation`: one
named curve per job, 40–70 ms stagger, exits 30% shorter than entrances, no
`scale(0)`, loops as a sine, reduced motion keeps the fade and drops the
transform.

### 1. Dot Matrix

*File:* `portfolio/components/dot-matrix.ts`

```
Build a field of dots that answers a pointer with one travelling wave, not a
random twinkle. Phase each dot by (col + row) so a single crest crosses the
grid diagonally; add a slow swell so it breathes instead of ticking. Dot radius
and colour both follow activation. Loop at 2200 ms. No hover states.
```

Motion: one sine for the wave, one at 3.7× period for the swell. Accept: 24×12
cells, activation stays in 0..1, the far corner peaks later than the near one.

### 2. Liquid Distortion

*File:* `portfolio/components/liquid-distortion.ts`

```
A lens on a still surface. Displace nearby points radially away from the
pointer with a smoothstep falloff (1 at centre, 0 at rim); beyond the radius
nothing moves. Launch four rings on a 260 ms stagger, each expanding on an
ease-out and fading with the square of its progress, so the surface settles.
```

Motion: falloff and ring opacity are both pure functions of time. Accept: rim
and centre endpoints exact, the first ring leads, a dead ring is invisible.

### 3. Particle Morph

*File:* `portfolio/components/particle-morph.ts`

```
One field of 180 particles rearranges from a ring into a sine wave. Pair by
index so nothing re-shuffles. Each particle travels on an arc bulging 26 px off
the straight line, staggered 18 ms with the stagger capped at the sixth slot.
Colour warms from signal-soft to signal as each particle lands.
```

Motion: `alongArc` + `staggered`, ease-move. Accept: t=0 is the source, the end
is the target, the midpoint is off the line, later particles start later.

### 4. Record Wall

*File:* `portfolio/components/record-wall.ts`

```
A quiet wall of eight record sleeves in a 4×2 grid. At rest nothing moves: no
idle animation, no shimmer. Only the hovered sleeve lifts 6 px, tilts up to 3.4°
on a slow drift, and brightens its border. A finger can drag a sleeve 48 px past
its cell, capped by a rubber band so it never leaves the wall.
```

Motion: durations from the shared table; drag uses `rubberBand`. Accept: no
overlap, rest tilt exactly 0, every sleeve centre hits its own record.

### 5. Rift Transition

*File:* `portfolio/components/rift-transition.ts`

```
A page change that tears open instead of cross-fading. A jagged seam opens on
ease-move to reveal the next page already behind it, holds, then closes 30%
faster than it opened. The outgoing page retires as the tear opens and does not
return. The seam is a 22-point polyline with seeded jitter, flush when closed.
```

Motion: open 0→1→0, monotonic both ways. Accept: the seam is straight at rest,
jagged when open, deterministic across replays, and the new page stays after the
close.

### 6. Floral Scramble

*File:* `portfolio/components/floral-scramble.ts`

```
A three-line headline that settles glyph by glyph. Each character has its own
reveal threshold and cycles through an ASCII pool until then; different seeds
flicker differently but replay identically. Five petals open behind each line as
it resolves, then hold. Nothing loops after the last glyph lands.
```

Motion: staggered stages at 180 ms, ease-reveal. Accept: exact text at
progress 1, unreadable at 0, length and spaces preserved, stable final frame.

### 7. Grid Collage

*File:* `portfolio/components/grid-collage.ts`

```
Four tiles rearrange between a hero-plus-stack layout and a 2×2 grid. Interpolate
each rectangle from its old box to its new one, staggered 45 ms on ease-move, so
the grid re-sets rather than snapping. Hold each layout, then morph back.
```

Motion: hand-written FLIP on geometry. Accept: t=0 equals layout A exactly, the
end equals B exactly, no overlap or overflow in either layout, tiles keep order.

### 8. Book Flip

*File:* `portfolio/components/book-flip.ts`

```
A page turns about its spine. The face width is |cos(angle)| so it goes edge-on
mid-turn and reappears as its back — never scale to 0. Cast a spine shadow that
peaks edge-on and vanishes when the page lands. Rule five lines on the page so
the turn is legible without a texture.
```

Motion: angle 0→π on ease-move. Accept: progresses monotonically, reaches
edge-on (<2 px) with shadow >0.95, back faces the reader after that, no reversal.

### 9. Warped Grid

*File:* `portfolio/components/warped-grid.ts`

```
A 15×9 lattice that leans toward the pointer. Pull each intersection by
falloff(distance) × strength, with strength kept below the radius so the grid
can never fold through itself. Node dots appear only where the pull is visible.
The pointer follows a slow Lissajous path.
```

Motion: two sine harmonics for the pointer. Accept: far points still, pull
bounded by strength, closer points move further, a warped row stays in x order.

### 10. Walkthrough Zoom

*File:* `portfolio/components/walkthrough-zoom.ts`

```
A camera dollies through four rooms and arrives closer at each stop: position
interpolates along the stop list while zoom climbs 1× → 2.6× across the whole
run. Draw receding room frames, the reached stops, and a dashed focus box at the
camera's frame.
```

Motion: ease-move over 6000 ms, injectable easing so a linear run lands exactly
on a stop. Accept: starts at stop 1 and 1×, ends at the last stop and 2.6×, zoom
never decreases, linear midpoint sits exactly on the middle stop.

---

## Rebuilding a component

1. Copy the closest module; keep `definePortfolio` and the `build(t, area,
   palette)` signature.
2. Put every timing constant in `core/motion.ts` rather than inline.
3. Write the checks first — start/end frames, monotonicity, bounds — then the
   paint calls.
4. `bun run run-portfolio.ts` must stay at 10/10 before the change ships.
