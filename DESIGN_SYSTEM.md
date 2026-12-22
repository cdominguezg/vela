# Vela Design System

## Purpose

This document defines the visual language of Vela.

All UI work must follow these rules.

Do not introduce new colors, radii, shadows, spacing conventions, typography rules, or visual patterns unless this document is explicitly updated first.

Vela should feel:

> Light-first. Neutral. Translucent. Content-driven. Minimal. Calm. Native-feeling.

The visual direction is inspired by modern Apple interface principles and translucent glass-like materials, but Vela must remain its own product.

---

# 1. Core principles

## Light-first

Vela is designed primarily for a light interface.

Do not implement dark mode unless explicitly requested in a later task.

## Content first

The interface itself should remain visually quiet.

Color should primarily come from:

- channel logos;
- posters;
- backdrops;
- media artwork;
- status indicators where necessary.

The UI chrome must not compete with the content.

## Soft depth

Depth should come from:

- translucency;
- subtle blur;
- very light borders;
- restrained shadows;
- spacing.

Do not simulate depth with heavy shadows or strong borders.

## Minimal color

Use the accent color sparingly.

Do not turn the interface into a blue-themed application.

Accent color is reserved for:

- primary actions;
- active navigation;
- selected items;
- focus states;
- small interactive highlights.

---

# 2. Color tokens

Use only these base colors unless this document is explicitly changed.

```css
:root {
  --color-background: #f5f7fa;

  --color-surface: #ffffff;
  --color-surface-muted: #f8fafc;

  --color-glass-subtle: rgba(255, 255, 255, 0.55);
  --color-glass: rgba(255, 255, 255, 0.72);
  --color-glass-elevated: rgba(255, 255, 255, 0.86);

  --color-border: rgba(15, 23, 42, 0.07);
  --color-border-strong: rgba(15, 23, 42, 0.11);

  --color-text-primary: #111827;
  --color-text-secondary: #667085;
  --color-text-tertiary: #98a2b3;

  --color-accent: #5b7cfa;
  --color-accent-hover: #4969e8;
  --color-accent-soft: rgba(91, 124, 250, 0.10);

  --color-success: #34c759;
  --color-warning: #ff9f0a;
  --color-error: #ff453a;

  --color-video-background: #000000;
  --color-text-on-video: rgba(255, 255, 255, 0.86);
}
```

The video colors are only for the player area: the letterbox around the picture and messages shown in its place.

Do not introduce decorative gradients by default.

Do not use saturated background colors for large surfaces.

---

# 3. Glass materials

Vela uses a restrained glass-like material system.

## Subtle glass

Use for:

- low-priority floating surfaces;
- secondary overlays;
- subtle containers.

```css
background: var(--color-glass-subtle);
backdrop-filter: blur(18px) saturate(130%);
```

## Standard glass

Use for:

- sidebars;
- toolbars;
- search surfaces;
- floating navigation.

```css
background: var(--color-glass);
backdrop-filter: blur(24px) saturate(140%);
```

## Elevated glass

Use for:

- modals;
- popovers;
- dropdowns;
- important floating controls.

```css
background: var(--color-glass-elevated);
backdrop-filter: blur(28px) saturate(145%);
```

Always provide a sensible fallback background where required.

Do not apply glass styling to every element.

---

# 4. Where glass should be used

Glass is appropriate for:

- sidebar;
- top toolbar;
- search;
- modal windows;
- dropdowns;
- context menus;
- floating player controls;
- floating action surfaces.

Glass should generally not be used for:

- every movie card;
- every channel row;
- every list item;
- every content section;
- posters;
- large content grids;
- plain text blocks.

Content areas should usually remain clean and simple.

---

# 5. Borders

Use thin, low-contrast borders.

Default:

```css
border: 1px solid var(--color-border);
```

Stronger separation only when necessary:

```css
border: 1px solid var(--color-border-strong);
```

Do not use dark outlines around cards.

Do not use borders purely as decoration.

---

# 6. Border radius

Use only these radius tokens.

```css
:root {
  --radius-sm: 8px;
  --radius-md: 12px;
  --radius-lg: 18px;
  --radius-xl: 24px;
}
```

Recommended usage:

```text
Small controls          → 8px
Buttons / inputs        → 12px
Cards / media surfaces  → 12–18px
Panels                  → 18px
Modals / large glass    → 24px
```

Do not invent arbitrary values such as:

```text
13px
17px
21px
27px
```

---

# 7. Shadows

Shadows must remain subtle.

## Small elevation

```css
box-shadow:
  0 1px 2px rgba(15, 23, 42, 0.04),
  0 4px 12px rgba(15, 23, 42, 0.04);
```

## Floating elevation

```css
box-shadow:
  0 8px 32px rgba(15, 23, 42, 0.10);
```

Do not use:

- very dark shadows;
- dramatic elevation;
- glowing shadows;
- colored shadows.

---

# 8. Typography

Use the system font where possible.

```css
font-family:
  Inter,
  -apple-system,
  BlinkMacSystemFont,
  "Segoe UI",
  sans-serif;
```

Preferred weights:

```text
400 — Regular
500 — Medium
600 — Semibold
```

Avoid excessive bold text.

Do not use `700`, `800`, or `900` unless explicitly justified.

---

# 9. Type scale

Use a restrained hierarchy.

```css
--text-xs: 12px;
--text-sm: 14px;
--text-base: 16px;
--text-lg: 18px;
--text-xl: 22px;
--text-2xl: 28px;
--text-3xl: 34px;
```

Recommended usage:

```text
Metadata / helper text  → 12px
Secondary labels        → 14px
Body                    → 16px
Section titles          → 18–22px
Page title              → 28px
Hero title              → 34px
```

Do not create large marketing-style headings inside normal application screens.

---

# 10. Spacing

Use a consistent 4px-based spacing system.

```css
--space-1: 4px;
--space-2: 8px;
--space-3: 12px;
--space-4: 16px;
--space-5: 20px;
--space-6: 24px;
--space-8: 32px;
--space-10: 40px;
--space-12: 48px;
```

Prefer generous whitespace.

Do not compress interfaces unnecessarily.

---

# 11. Buttons

## Primary button

Use for one clear primary action.

Style:

- accent background;
- white text;
- medium weight;
- `12px` radius;
- no heavy shadow.

```css
background: var(--color-accent);
color: white;
border-radius: var(--radius-md);
```

Hover:

```css
background: var(--color-accent-hover);
```

## Secondary button

Use neutral glass or surface styling.

```css
background: var(--color-glass);
border: 1px solid var(--color-border);
color: var(--color-text-primary);
```

## Destructive button

Use error color only where destructive intent must be obvious.

Do not make every destructive action a permanently bright red button.

---

# 12. Inputs

Inputs should look clean and integrated.

Recommended:

```css
background: rgba(255, 255, 255, 0.78);
border: 1px solid var(--color-border);
border-radius: var(--radius-md);
```

Focus state:

```css
border-color: var(--color-accent);
box-shadow: 0 0 0 3px var(--color-accent-soft);
```

Do not use thick focus outlines unless needed for accessibility.

Do not remove keyboard-visible focus states.

---

# 13. Navigation

Primary desktop navigation should prefer a sidebar.

The sidebar should:

- feel visually light;
- use glass material;
- avoid strong separators;
- use icon + label where appropriate;
- clearly distinguish active state without a large colored block.

Selected item recommendation:

```css
background: var(--color-accent-soft);
color: var(--color-text-primary);
```

Accent color may be used on the selected icon.

---

# 14. Content cards

Media cards should let the artwork dominate.

Do not add large white boxes around every poster.

Poster/movie cards should typically contain:

```text
Artwork
Title
Optional secondary metadata
```

Avoid:

- oversized shadows;
- large borders;
- excessive labels;
- multiple buttons permanently visible.

Interactive controls may appear on hover where appropriate.

---

# 15. Channel rows

Channel lists should be dense enough for browsing but not cramped.

Each row may include:

```text
Logo
Channel name
Current program
Time/progress if available
Optional lightweight status
```

Do not put every row inside a separate glass card.

Prefer simple list surfaces with subtle hover states.

---

# 16. Hover states

Hover states must be subtle.

Good:

```css
background: rgba(15, 23, 42, 0.035);
```

or:

```css
transform: translateY(-1px);
```

when appropriate.

Do not scale controls aggressively.

Do not use dramatic animation.

---

# 17. Motion

Animation should feel quick and functional.

Recommended durations:

```text
Fast        → 120ms
Standard    → 180ms
Large       → 240ms
```

Preferred easing:

```css
cubic-bezier(0.2, 0.8, 0.2, 1)
```

Do not add animation solely for visual spectacle.

Avoid:

- bouncing;
- excessive spring effects;
- long fades;
- constant ambient animations.

---

# 18. Status colors

Use status colors only to communicate state.

```text
Success → #34C759
Warning → #FF9F0A
Error   → #FF453A
```

Do not use status colors decoratively.

A successful state does not need to turn an entire panel green.

---

# 19. Iconography

Use one icon family consistently.

If an icon library already exists in the repository, reuse it.

If none exists, choose one lightweight library and document it before introducing it.

Icons should generally use:

```text
16px
18px
20px
24px
```

Do not mix unrelated icon styles.

Do not use emoji as application icons.

---

# 20. Native-feeling desktop behavior

Vela is a desktop application, not a website.

Avoid common web-dashboard patterns such as:

- giant hero sections;
- marketing cards;
- excessive boxed layouts;
- dashboard stat widgets;
- browser-like page chrome;
- overly large buttons.

Favor:

- compact toolbars;
- sidebars;
- native-feeling controls;
- contextual actions;
- keyboard navigation;
- desktop-appropriate information density.

---

# 21. Window chrome

Where technically reasonable, the application should visually integrate its top-level layout with the operating system window.

Do not implement platform-specific custom titlebar behavior unless explicitly included in a task.

Do not sacrifice window controls, drag behavior, accessibility, or usability for aesthetics.

---

# 22. Accessibility

Visual minimalism must not reduce usability.

Maintain:

- sufficient text contrast;
- visible focus states;
- keyboard navigation;
- readable font sizes;
- meaningful hover/active states;
- non-color-only error indicators.

Do not rely exclusively on translucency to communicate boundaries.

---

# 23. Responsive desktop behavior

Vela targets desktop layouts first.

Primary targets:

```text
Windows
macOS
Linux
```

Layouts must remain usable when the window becomes narrower.

Do not design only for a fixed 1440px screenshot.

Avoid mobile-first patterns unless a later task explicitly targets mobile.

---

# 24. Forbidden visual patterns

Do not introduce:

- dark mode;
- neon effects;
- purple SaaS gradients;
- glass on every card;
- strong blue backgrounds;
- oversized shadows;
- excessive gradients;
- random radius values;
- inconsistent spacing;
- marketing-page layouts;
- Material Design styling;
- Bootstrap-style controls;
- giant floating action buttons;
- overly animated navigation;
- decorative blur without purpose.

---

# 25. CSS / token implementation

All visual values should be represented as reusable design tokens.

Do not repeatedly hardcode:

```css
#5b7cfa
12px
24px
rgba(...)
```

throughout individual components.

Centralize tokens in the existing styling/theme location used by the project.

If no theme location currently exists, create one minimal centralized token file.

Do not introduce a full theming framework solely for these tokens.

---

# 26. Component styling rule

Before creating a new visual pattern, check whether an existing Vela component already solves the same problem.

Reuse where appropriate.

Do not create five different button styles.

Do not create multiple unrelated card systems.

The design language must remain consistent across screens.

---

# 27. Content should supply personality

Vela's UI chrome should remain mostly:

```text
white
off-white
gray
glass
small amounts of blue
```

The visual richness should come from IPTV content:

```text
logos
posters
backdrops
live thumbnails
media artwork
```

The application should still feel alive when media artwork is present without requiring decorative UI colors.

---

# 28. Design review checklist

Every new screen must be checked against:

- Is it light-first?
- Is the content more visually prominent than the chrome?
- Is glass used sparingly?
- Are only approved colors used?
- Are only approved radii used?
- Are only approved spacing tokens used?
- Are shadows subtle?
- Is accent blue being overused?
- Does it feel like a desktop application rather than a SaaS dashboard?
- Are interactions understandable without decorative complexity?

If any answer is no, adjust the screen before considering it complete.

---

# 29. Rule for agents

Do not make independent visual-design decisions outside this document.

If a required UI cannot be expressed cleanly using this design system:

1. implement the closest valid version;
2. document the limitation;
3. do not invent a new visual language;
4. request/update the design system separately before introducing new tokens.

This document is the source of truth for Vela's visual styling.
