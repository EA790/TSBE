# SKILL — installed skills

Generated from `.agents/skills/` by `bun run _engine/TSBE/skills/run-skills.ts generate`.
Do not hand-edit: change the tree, then regenerate. `check` fails when the two disagree.

75 skills from 8 repositories. Repository links are the install source;
a skill is only loaded when its trigger matches the task.

## Essential capabilities (never pruned)

- **typescript** — `typescript-patterns`
- **react** — `react-patterns`, `react-performance`
- **motion** — `motion-foundations`, `motion-patterns`, `motion-advanced`
- **design system** — `design-system`, `impeccable`, `charles-design-principles`
- **security** — `security-review`, `security-audit`
- **testing** — `e2e-testing`, `tdd`

## Lazy loading

Skills at or over 1 MB are read on demand, not on every turn:

- `security-audit` (1.7 MB) — `bun run run-skills.ts open security-audit`
- `charles-create-graphics` (14.2 MB) — `bun run run-skills.ts open charles-create-graphics`
- `charles-liquid-glass` (2.0 MB) — `bun run run-skills.ts open charles-liquid-glass`
- `hallmark` (7.1 MB) — `bun run run-skills.ts open hallmark`
- `impeccable` (2.3 MB) — `bun run run-skills.ts open impeccable`
- `anatomy` (27.6 MB) — `bun run run-skills.ts open anatomy`

Every other skill is small enough to read whole when its trigger fires.

## LemonFace0309/charles-skills

<https://github.com/LemonFace0309/charles-skills> — 7 skills

- **charles-color-analysis** — Critiques the colour of a visual or palette with measurements: routes by what it's for (graphic, landing page, app, palette), measures area, lightness, hue gaps, chroma, tempera… · 521 kB
- **charles-create-graphics** — Makes posters and stamps with live type in one look: botanical, space age, Japanese Swiss, neo-Swiss, motion blur sports poster, hard tech, soft focus, magazine cover, American… · **14.2 MB**, load on demand
- **charles-design-principles** — Builds and critiques UI on principles: few alignment lines, optical spacing, one style and one temperature, OKLCH colour, type by role, clean layers (fades, blends, masks, shado… · 645 kB
- **charles-liquid-glass** — Puts a draggable liquid-glass tile on a web page's hero that bends the real photo and headline under it, in four looks (prism warp, deep dome, clear crystal, frost veil), and pi… · **2.0 MB**, load on demand
- **charles-polish** — Takes a working interface from fine to exceptional: names the weakest thing, fixes the invisible details (states, hit areas, contrast, layout shift, type) and makes motion corre… · 89 kB
- **charles-unslop** — Turns AI-looking UI into a designed interface with a point of view: audits the tells, writes a direction from the product, deletes before restyling, fixes copy, layout, spacing,… · 729 kB
- **charles-ux-animation** — Decides how an interface moves and responds, and whether people can find, choose and finish things: easing, timing, springs, stagger, arcs, number rolls, text morphs, press and… · 504 kB

## cloudflare/security-audit-skill

<https://github.com/cloudflare/security-audit-skill> — 1 skill

- **security-audit** — Security guidance and vulnerability review for codebases, APIs, services, CLI tools, libraries, and daemons. · **1.7 MB**, load on demand

## wheresryan22/anatomy

<https://github.com/wheresryan22/anatomy> — 1 skill

- **anatomy** — Build crafted, highly detailed, interactive isometric SVG figures that explain a technical idea as a real physical object (a test rig, a dial gauge, a cabinet of drawers, a plot… · **27.6 MB**, load on demand

## mattpocock/skills

<https://github.com/mattpocock/skills> — 40 skills

- **ask-matt** — Ask which skill or flow fits your situation. · 17 kB
- **chief-of-staff** — Delegate the work to fresh subagents and remember what it taught you in a dated wiki, so the next session picks up the thread. · 5 kB
- **claude-handoff** — Hand the current conversation off to a fresh background agent that picks up the work immediately. · 2 kB
- **code-review** — Review the changes since a fixed point (commit, branch, tag, or merge-base) along two axes: Standards (does the code follow this repo's documented coding standards?) and Spec (d… · 7 kB
- **codebase-design** — Shared vocabulary for designing deep modules. · 12 kB
- **diagnosing-bugs** — Diagnosis loop for hard bugs and performance regressions. · 10 kB
- **domain-modeling** — Build and sharpen a project's domain model. · 9 kB
- **git-guardrails-claude-code** — Set up Claude Code hooks to block dangerous git commands (push, reset --hard, clean, branch -D, etc.) before they execute. · 3 kB
- **grill-me** — A relentless interview to sharpen a plan or design. · 0 kB
- **grill-with-docs** — A relentless interview to sharpen a plan or design, which also creates docs (ADR's and glossary) as we go. · 0 kB
- **grilling** — Grill the user relentlessly about a plan, decision, or idea. · 2 kB
- **handoff** — Compact the current conversation into a handoff document for another agent to pick up. · 1 kB
- **implement** — Implement a piece of work based on a spec or set of tickets. · 1 kB
- **implement-spec** — Implement the result of /to-spec and /to-tickets in code. · 3 kB
- **improve-codebase-architecture** — Scan a codebase for deepening opportunities, present them as a visual HTML report, then grill through whichever one you pick. · 12 kB
- **loop-me** — Grill me about specs for the workflows I want to build, within this workspace. · 3 kB
- **migrate-to-shoehorn** — Migrate test files from `as` type assertions to @total-typescript/shoehorn. · 3 kB
- **perfect-docs** — The target state for a library's documentation site: quick starts, Learn, Guides and Reference, one home per fact, concepts taught in learning-graph order, every code example ch… · 13 kB
- **pr** — Use when writing a PR body. · 5 kB
- **prototype** — Build a throwaway prototype to answer a design question. · 15 kB
- **research** — Investigate a question against high-trust primary sources and capture the findings as a Markdown file in the repo. · 1 kB
- **retro** — Conduct a retrospective on a coding session. · 4 kB
- **scaffold-exercises** — Create exercise directory structures with sections, problems, solutions, and explainers that pass linting. · 4 kB
- **setup-matt-pocock-skills** — Configure this repo for the engineering skills: set up its issue tracker, triage label vocabulary, and domain doc layout. · 21 kB
- **setup-pre-commit** — Set up Husky pre-commit hooks with lint-staged (Prettier), type checking, and tests in the current repo. · 2 kB
- **setup-ts-deep-modules** — Wire dependency-cruiser into a TypeScript repo so each package is a deep module, with implementation hidden in subfolders and reachable only through its entry-point files. · 11 kB
- **software-factory** — Shared language for designing a software factory: the tasks it runs and the services it plugs into. · 42 kB
- **tdd** — Test-driven development. · 8 kB
- **teach** — Teach the user a new skill or concept, within this workspace. · 16 kB
- **to-questionnaire** — Turn a decision you can't fully answer into a questionnaire for someone else to fill in. · 3 kB
- **to-spec** — Turn the current conversation into a spec and publish it to the project issue tracker: no interview, just synthesis of what you've already discussed. · 3 kB
- **to-tickets** — Break a plan, spec, or the current conversation into a set of tracer-bullet tickets, each declaring its blocking edges, published to the configured tracker (edges as text in one… · 6 kB
- **triage** — Move issues and external PRs through a state machine of triage roles, categorise, verify, grill if needed, and write agent-ready briefs. · 19 kB
- **wait-what** — Stop. · 1 kB
- **wayfinder** — Plan a huge chunk of work (more than one agent session can hold) as a shared map of decision tickets on your issue tracker, and resolve them one at a time until the way to the d… · 12 kB
- **wizard** — Generate an interactive bash wizard that walks a human through steps only they can perform. · 13 kB
- **writing-beats** — Writing, exploit; assemble raw material into a journey of beats, grounding each term before a beat leans on it. · 5 kB
- **writing-for-agents** — Writing documents for agents. · 13 kB
- **writing-fragments** — Writing, explore: mine raw fragments, no structure yet. · 4 kB
- **writing-shape** — Writing, exploit: shape raw material into an article, paragraph by paragraph. · 6 kB

## Nutlope/hallmark

<https://github.com/Nutlope/hallmark> — 1 skill

- **hallmark** — Design skill for websites and new pages that look designed, not generated. · **7.1 MB**, load on demand

## pbakaus/impeccable

<https://github.com/pbakaus/impeccable> — 1 skill

- **impeccable** — Use when the user wants to design, redesign, shape, critique, audit, polish, simplify, harden, animate, or otherwise improve a frontend interface: websites, landing pages, dashb… · **2.3 MB**, load on demand

## DietrichGebert/ponytail

<https://github.com/DietrichGebert/ponytail> — 7 skills

- **ponytail** — > · 3 kB
- **ponytail-audit** — > · 5 kB
- **ponytail-debt** — > · 2 kB
- **ponytail-gain** — > · 2 kB
- **ponytail-help** — > · 3 kB
- **ponytail-review** — > · 5 kB
- **ponytail-task-to-pr** — > · 8 kB

## affaan-m/ECC

<https://github.com/affaan-m/ECC> — 17 skills

- **accessibility** — Design, implement, and audit accessible UI to WCAG 2.2 Level AA across Web, iOS, and Android — semantic ARIA roles and labels, accessibility traits and hints, focus management,… · 7 kB
- **bun-runtime** — Bun as runtime, package manager, bundler, and test runner. · 6 kB
- **design-system** — Generate a design system from an existing codebase or audit one for visual consistency: extract tokens (colors, typography, spacing, shadows) into design-tokens.json and CSS cus… · 3 kB
- **e2e-testing** — Playwright E2E testing patterns, Page Object Model, configuration, CI/CD integration, artifact management, and flaky test strategies. · 8 kB
- **frontend-design-direction** — Set an ECC-specific frontend design direction for production UI work. · 12 kB
- **frontend-patterns** — Frontend development patterns for React, Next.js, state management, performance optimization, and UI best practices. · 15 kB
- **liquid-glass-design** — iOS 26 Liquid Glass design system — dynamic glass material with blur, reflection, and interactive morphing for SwiftUI, UIKit, and WidgetKit. · 9 kB
- **make-interfaces-feel-better** — Apply concrete design-engineering details that make interfaces feel polished. · 5 kB
- **motion-advanced** — Advanced motion patterns for React / Next.js — drag & drop, gestures, text animations, SVG path drawing, custom hooks, imperative sequences (useAnimate), loaders, and the full A… · 18 kB
- **motion-foundations** — Motion tokens, spring presets, performance rules, device adaptation, accessibility enforcement, and SSR safety for React / Next.js using motion/react. · 10 kB
- **motion-patterns** — Production-ready animation patterns for React / Next.js — button, modal, toast, stagger, page transitions, exit animations, scroll, and layout — built on motion-foundations toke… · 13 kB
- **react-patterns** — React 18/19 patterns including hooks discipline, server/client component boundaries, Suspense + error boundaries, form actions, data fetching, state management decision trees, a… · 11 kB
- **react-performance** — React and Next.js performance optimization patterns adapted from Vercel Engineering's React Best Practices (https://github.com/vercel-labs/agent-skills). · 18 kB
- **scientific-thinking-scholar-evaluation** — Structured scholarly-work evaluation for papers, proposals, literature reviews, methods sections, evidence quality, citation support, and research-writing feedback. · 5 kB
- **security-review** — Security review checklist and patterns for adding authentication, handling user input, managing secrets, creating API endpoints, or implementing payment and sensitive features. · 23 kB
- **typescript-patterns** — TypeScript patterns for strict, type-safe, maintainable code in modern TypeScript and JavaScript applications. · 23 kB
- **vite-patterns** — Vite build tool patterns including config, plugins, HMR, env variables, proxy setup, SSR, library mode, dependency pre-bundling, and build optimization. · 17 kB

## Provenance and pruning

- ECC shipped 329 skills; the 16 kept are the TypeScript, React, motion, design-system,
  security and testing ones, because the rest were outside this project and the tree has a
  file budget. The lock records the curated set with its source and commit; the check
  reports anything recorded but not installed instead of deleting the provenance.
- `impeccable/impeccable` and `impeccable-ai/impeccable` are both 404. The real repository is
  `pbakaus/impeccable` (design vocabulary for coding agents); that is what is installed.
- `anatomy` is 27 MB because it ships A4 PDFs of its examples. The instructions are read on
  demand with `open anatomy`; the examples are opened only when a figure is actually being built.
