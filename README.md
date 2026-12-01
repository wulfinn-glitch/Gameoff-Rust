# Shiftling

A small top-down, **Sekiro-inspired deflect-and-posture duel** built in **Rust** with **Bevy 0.18** for
**GitHub Game Off** (theme: **SHIFT**).

The grid never stops shifting, and the Wardens have come to freeze it. You are a
lone blob who shifts with it. You lock on, **shift** around them,
slip their shots, and either cut them down or **parry their bullets straight back
at them**.

> Jam build: the core combat loop is complete; content (enemy types, levels, audio)
> is still small.

---

## Controls

| Key | Action |
| --- | --- |
| `W A S D` | Move |
| `TAB` | Lock on to the nearest Warden |
| `Q` (tap) | **Deflect**: tap right before a hit lands |
| `Q` (hold) | Guard: blocks, but drains your guard meter |
| `E` | Strike (3-hit combo). On a posture-broken Warden: **deathblow** |
| **Double tap a direction** (or `SHIFT`) | **Shift**: a quick invulnerable dash |

`ESC` returns to the menu.

**Controller** (Sekiro-style): left stick / D-pad move (flick twice to shift),
`RB`/`RT` strike, `LB`/`LT` deflect / guard, `A` or `B` shift, `R3` or `Y` lock on,
`Start` menu.

Debug keys: `F1` debug view (hitboxes, ranges, FPS), `F2` effects palette editor,
`F` (debug only) force every enemy to fire.

---

## How it plays

Inspired by **Sekiro**: the fight is about **deflecting**, not trading hits.

- **Deflect** (tap `Q` just before impact). You get a clean clang, a spark burst
  and a tiny freeze, and chained deflects rise in pitch. Mashing `Q` shrinks the
  window, so time it.
- Wardens have a **posture bar** (above them) that fills from the centre.
  Deflecting their swings fills it fast, deflected bullets that fly back at them
  fill it too, and your strikes add a little. It recovers if you stop pressuring.
- When posture **breaks** they reel, with a red ring and an `E` prompt. Strike for an
  instant **deathblow**.
- Wardens fire **aimed shots** (an aim laser that locks just before the shot) and
  swing **melee strings of 2–3 hits** (a red danger zone fills before each).
- **Perilous attacks** (purple, `!!`) can't be deflected or blocked. **Shift**
  through them (the theme: **SHIFT**).
- Your **guard meter** (yellow) is your stamina. Shifting and striking spend it,
  guarding (hold `Q`) and getting hit drain it hard, and **deflecting refills it**.
  It regenerates quickly once you stop spending. When it's too low to shift it
  turns orange. Empty means you're **guard-broken**: staggered and open for a
  second.
- Prompts (story, HUD, menu, deathblow) switch to controller buttons
  automatically when a pad is connected.

## Building

Requires a recent stable Rust toolchain (edition 2024).

```bash
cargo run --release
```

On Linux, `.cargo/config.toml` links with `clang` + `mold` for faster builds. Install
both, or delete that file.

Web build (uses `index.html` with [Trunk](https://trunkrs.dev)):

```bash
rustup target add wasm32-unknown-unknown
trunk build --release   # output in dist/ (relative paths, see Trunk.toml)
cd dist && zip -r ../shiftling-web.zip . -x '.trunk-lock' -x '.stage/*'
```

Upload the zip to itch.io as an HTML game ("This file will be played in the
browser"), viewport 800×800.

---

## Tech

- **Bevy 0.18** (ECS, rendering, UI, states)
- **bevy_rapier2d** for colliders and sensor hitboxes (attack cone and parry cone)
- **bevy_pretty_text** for the typewriter story intro and animated text
- **bevy_egui** for the live effects/palette debug menu
- A custom **WGSL grid shader** (`assets/shaders/grid.wgsl`) that ripples with impacts
  and lights up around bullets and the player
- Procedural slash/shockwave meshes rebuilt every frame (`src/slash.rs`)
- 8-bit sound effects synthesised by a small bfxr-style generator
  (`tools/sfxgen.py` → `assets/audio/`). Re-run it to tweak sounds.

### Code map

| File | What lives there |
| --- | --- |
| `src/main.rs` | App setup, plugin + system registration, game states |
| `src/states.rs` | `Story → Menu → Playing` flow |
| `src/story.rs` | Typewriter story intro that also teaches the controls |
| `src/menu.rs` | Play / Quit menu |
| `src/player.rs` | Player state machine (parry/block/attack windup/active/recover), combo + input buffer, lock-on orbit, dodge/sidestep/lunge, hit resolution |
| `src/enemy.rs` | Wardens: spacing AI, shot/melee brain, telegraphs, bullets, parried-bullet hits, health bars, death, waves, HUD |
| `src/bullet.rs` | Bullets and lifetimes |
| `src/health.rs`, `src/posture.rs`, `src/uibar.rs` | Stats and a generic animated stat-bar UI |
| `src/juice.rs` | Hitstop, camera trauma shake, directional kick, zoom punch, squash & stretch |
| `src/slash.rs` | Procedural slash / parry / shockwave meshes |
| `src/grid.rs` + `assets/shaders/grid.wgsl` | Reactive background grid |
| `src/fx.rs` | Central colour palette + `F2` editor |
| `src/lockon_ui.rs` | Animated lock-on reticle |
| `src/fonts.rs` | Embedded fonts |
| `src/audio.rs` | Embedded 8-bit SFX and a play queue |
| `src/jelly.rs` | Soft-body blob outlines (visual only; colliders stay round) |

---

## Dev log (from the git history)

Built over roughly a week of jam time, **27 commits** on `dev`.

**Nov 18: Foundations.** Project set up with Bevy + Rapier (with Trunk for web).
Test enemies, closest-enemy detection with a `Closest` marker component, and
**lock-on** to the nearest enemy.

**Nov 19–20: Movement.** Facing logic for player and enemies, movement split into
separate systems (free movement vs. orbiting a locked target), a **debug mode**, and
**double-tap dashing**, then smoothed with an ease-out curve.

**Nov 21: Enemies fight back.** Enemy shooting and bullets, a written plan for the
combat system, enemies detecting and turning to face the player, and a basic
`Health` component.

**Nov 22: The combat core (the biggest day).**
- Combat **state machine** (`PlayerAction`) with timed windup / active / recover
  states and ranges.
- **Health bar** (merged via PR #1 from `health-comp`), then a **Posture bar**,
  then both refactored into one **generic `StatBar<T>` UI**.
- Sector-shaped **attack and parry hitboxes** and their resolvers.
- Bullets damage the player. **Parry** restores posture, **block** costs it.

**Nov 23–24: Making it feel good.** A procedural **shader grid background** that
reacts to impacts, then a big feel pass: palette settings menu, **flashy slash
effects**, a 3-hit combo with input buffering, **hitstop**, **camera shake**, hit
flashes, and a lock-on reticle.

**Nov 25:** A bigger, cleaner **perfect-parry shockwave**.

**Dec 1: Jam polish.**
- Story intro with typewriter text that teaches the controls.
- Play / Quit main menu and game states.
- Wardens fire on their own with a readable telegraph and bursts. Knockback, health
  bars, death bursts and enemy waves.
- Player death screen.
- Smoother orbit that holds its radius, double-tap sidesteps that follow the curve,
  `SPACE` dodge with i-frames, and dash afterimages.
- Attack lunge, squash & stretch, directional camera kick, zoom punches, heavier
  finisher, smooth-noise shake.
- Custom fonts, 8-bit SFX, SHIFT theme (Shift key, story).
- Renamed to **Shiftling**. Soft jelly bodies with eyes, glowing bullets with
  trails, Warden melee attacks, aim-laser and danger-zone telegraphs, parries that
  stun, wave banner and kill counter, arena border.

---

## Credits

- Design, code and art direction: **Kshitij Aucharmal**
- Fonts: [Luckiest Guy](https://fonts.google.com/specimen/Luckiest+Guy) (Apache 2.0)
  and [Lilita One](https://fonts.google.com/specimen/Lilita+One) (SIL OFL 1.1).
  Licenses are in `assets/fonts/`
- Engine: [Bevy](https://bevyengine.org). Physics: [Rapier](https://rapier.rs).
  Text effects: [bevy_pretty_text](https://github.com/void-scape/bevy_pretty_text).

### AI assistance disclosure

The Dec 1 polish pass (story intro, menu, enemy auto-fire / waves, movement and
juice tuning, fonts, and this README) was done with help from an AI coding
assistant (Claude Code). Everything before that is in the commit history above.

## License

MIT. See `LICENSE`.
