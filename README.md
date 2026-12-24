# dvd.step

A disc that can't quite read your audio. Up to three devices on a step sequencer:
the CD player skips, a hand scratches the disc, the drive loses speed, an old converter
crushes it, the error correction hides what it can't read.

Part of the DVD release. Built with [nih-plug](https://github.com/robbert-vdh/nih-plug) (Rust).
Formats: VST3 and CLAP, Windows x64 (Linux/macOS build from source).
Musical models: skipping-CD glitch music for the sound, sampler grooveboxes and
glitch repeaters for the way it plays.

## Using it

The window reads top to bottom: **Master** (global), **Lanes** (when something happens),
the **device panel** (what happens). Every value lives in exactly one place.

- **Master**: Wear (pushes every device from a clean to a scratched disc, automate it),
  Seed + **new take**, Mix, Out, Bypass.
- **Lanes**: start with one, **+ lane** adds a second and third, in series (A → B → C).
  Each lane head shows its device: click it to show the lane below, **▼** picks another device.
  - **every / set / fill**: every step fires the device, only the steps you set fire, or the lane stays
    dry and only plays a fill (settings in the Fill box).
  - **Length × rate**: drag up/down, scroll, click = up, right click = down.
    Different lengths make polyrhythms.
  - **mix**: how much of this lane plays into the next one.
  - **⊘** mute, **⚄** generate steps, **✕** clear, **⋯** move the lane up/down (the order changes the
    sound) or remove it.
  - **Steps**: click an empty step to set it (with the lane variant), drag to paint, right click to clear,
    mouse wheel to change the variant. Click a set step to edit that step.
- **Device panel**: the variant row, six knob displays and three boxes that never move:
  - **Trigger**: Span (how many steps one trigger lasts), Vary (every trigger rolls its knobs a little and
    sometimes the variant), When (the condition of a step: always, fill, !fill, 1:2, 1:4, 75 / 50 / 25 %).
  - **Motion** (optional, any device): **repeat**, **roll** or **stretch** after the device, with its own
    loop length (1/4 … 1/64, triplets included). **Spread ⚄**: at 0 the length stays fixed; turn it up and
    every trigger rolls a new length around the set one. The display shows the odds, red = playing now.
  - **Fill**: every **x1 … x16** lane cycles, the **last n** steps. **Wild** = how far the fill leaves the
    pattern. The timeline shows one block per lane cycle, the fill in red. Steps with the condition
    fill / !fill follow this cycle in every mode.
- **Editing one step**: click a set step. The panel gets a red frame and says **step A·05**. Move a knob
  and it only changes for this step (dashed = lane value, red corner = locked, right click = back).
  The boxes that belong to the whole lane are veiled; click them, **lane** or press Esc to go back.
- **Seed**: randomness depends on the song position and the seed, so the same bar plays the same way
  every time. **new take** rolls another seed.
- The disc follows the lead device: skip jumps back, scratch rocks (a thumb sits on the disc), spin slows
  down, error freezes and scratches, crush pixelates, a fill flashes the rim, a motion leaves rings.
  The segment being looped shows as a red wedge under the laser, and every jump of the read head
  tears the data rings for a moment.
- Every knob is a little display that draws what it does. Drag it, use the mouse wheel, double click for
  the default. **◫** (top right) switches the displays between dither, plot and phosphor.
- Hover anything: the bottom line explains it.
- **Presets**: 40 factory presets in five groups: Single · Effect, Single · Rhythm, Multi · Poly
  (polyrhythms across lanes), Multi · Effect, Generate (sources to take apart: buzzes, grains, frame choirs).
- The window grows with the lanes (746 / 826 / 874 px). If the host refuses the resize, the
  content zooms to fit instead.

## Devices

| | Device | Model | Variants | Knobs |
|---|---|---|---|---|
| ↻ | skip | a CD player losing the track: jumps one disc revolution (120-290 ms, not on the grid), mutes while it seeks | skip, jump, lock, stuck | Radius, Sync, Gap, Copy, Tracks, Drift |
| ◀ | scratch | turntable, DJ CD player jog wheel | baby, chirp, transform, tear | Depth, Cycles, Curve, Cut, Frames, Tone |
| ◎ | spin | drive losing speed, portable CD player with a flat battery | stop, start, brake, wobble | Time, Curve, Steps, Stutter, Crush, Floor |
| ▦ | crush | old 12-bit sampler, smooth sample rate reduction, worn converter, fuzz (no digital clicks) | 12-bit, decim, worn, fuzz | Rate, Bits, Tone, Drive, Glitch, Sweep |
| ⚠ | error | CD error concealment | hold, seek, jump, smear | Length, Block, Dark, Bursts, Rejoin, Range |

How it stays musical (borrowed from glitch repeaters): every trigger captures fresh audio from its own start,
loops are fractions of the beat, fades scale with the slice length (tanh curves), random values are
rolled once per trigger and then held. "Giving up" is never just silence: error holds, seeks, jumps or
smears, spin stalls and restarts.

## Building

```
rustup target add x86_64-pc-windows-gnu            # only for cross-compiling from Linux
cargo xtask bundle dvd_step --release                  # native
cargo xtask bundle dvd_step --release --target x86_64-pc-windows-gnu
```
Bundles land in `target/bundled/`. Copy `dvd.step.vst3` to
`C:\Program Files\Common Files\VST3\`.

Offline renders (bars 1-2 stay dry in the preset render):
```
cargo run --release --example render -- input.wav out_dir 120    # every factory preset
cargo run --release --example devices -- input.wav out_dir 120   # every device × variant, the motions
```

`assets/prototype.html` is the clickable browser version of the window (0.3.4), with a demo per preset
when published next to a `demos/` folder (`examples/render.rs` writes them).

## Hacking on it

- `src/pattern.rs`: devices (variants, knob specs), motion, conditions, steps, lanes, presets.
  To add a device: a variant in `Device` (+ `ALL`, glyph, name, model, variants, knobs) and its render
  function in `dsp.rs`.
- `src/dsp.rs`: the engine. One `Stage` per lane with an input ring and a device-output ring.
  `on_step` decides whether a step fires (mode, condition, fill, span) and rolls the dice;
  `Trig` holds one trigger with all its state; `skip`, `scratch`, `spin`, `crush`, `error` render it;
  `render_motion` adds repeat / roll / stretch.
- `src/display.rs`: the knob displays, drawn pixel-native into small palette canvases
  (Bresenham lines, Bayer dither) and scaled ×2 without smoothing.
- `src/editor.rs`: the window, drawn with the egui painter. Colours are the constants at the top,
  `lanes` / `lane` draw the sequencer, `panel` the device panel, `popup` / `dragnum` the small widgets,
  `draw_disc` is the disc.

## License

GPL-3.0-or-later (required by the VST3 bindings).
Fonts: VT323 by Peter Hull, SIL OFL 1.1 (`assets/OFL.txt`);
DejaVu Sans for the symbols (`assets/DejaVu-LICENSE.txt`).
