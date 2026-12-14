# cliamp-plugin-vu-meter

https://github.com/user-attachments/assets/3a7b2d94-856d-48e6-b452-dd98e391ee41

A row of ten analog-needle VU meters for [cliamp](https://cliamp.stream), one per spectrum band. Needles are drawn at sub-pixel resolution with Unicode braille (U+2800 to U+28FF) so diagonals stay smooth at any swing angle. Sibling of [led-burst](https://github.com/AlexZeitler/cliamp-plugin-led-burst), [block-burst](https://github.com/AlexZeitler/cliamp-plugin-block-burst), and [reverb](https://github.com/AlexZeitler/cliamp-plugin-reverb).

## Install

The repository ships two builds of the same visualizer:

| cliamp | File | Language |
|--------|------|----------|
| 3.x | `vu-meter.wasm` | Rust, compiled to WebAssembly |
| 2.5 | `vu-meter.lua` | Lua |

Both draw the same frames. cliamp 3 does not load Lua plugins, and cliamp 2.5 does not load WebAssembly plugins.

### cliamp 3

```sh
cliamp plugins install AlexZeitler/cliamp-plugin-vu-meter
```

The installer shows the SHA-256 and the permissions of `vu-meter.wasm` and asks for your approval. The plugin needs no permissions. Then start cliamp and press `v` to cycle visualizers until `vu-meter` appears, or start it directly:

```sh
cliamp --visualizer vu-meter
```

To pin a specific version:

```sh
cliamp plugins install AlexZeitler/cliamp-plugin-vu-meter@v2.0.0
```

Remove with:

```sh
cliamp plugins remove vu-meter
```

### cliamp 2.5

```sh
cliamp plugins install AlexZeitler/cliamp-plugin-vu-meter
```

Then start cliamp and press `v` to cycle visualizers until `vu-meter` appears.

To pin a specific version:

```sh
cliamp plugins install AlexZeitler/cliamp-plugin-vu-meter@v1.0.0
```

Remove with:

```sh
cliamp plugins remove vu-meter
```

## Tuning

### cliamp 3

The cliamp 3 build sizes the meters to the panel, see [How it works](#how-it-works). The constants are in `src/lib.rs`:

| What | Where | Effect |
|------|-------|--------|
| Max swing angle | `SWING_DEG` | Maximum tilt from vertical at full level. Default 60. The layout sizes each meter so the tip reaches this angle; meters at the minimum width cap earlier so the tip stays inside the canvas. |
| Minimum needle height | `MIN_NEEDLE_H` | Fewest braille rows for the needle. Default 3. Panels with fewer lines show nothing. |
| Grid shapes | `GRIDS` | Meters per row and number of rows the layout tries. Default one row of ten and two rows of five. The shape with the tallest needle wins. |
| Row gap | `ROW_GAP` | Blank lines between two meter rows. Default 1. |
| Min gap | `MIN_GAP` | Minimum spaces between adjacent meters. Lower to fit wider meters in a narrow panel, raise for clearer separation. |
| Needle length fraction | `NEEDLE_FRACTION` | Fraction of canvas height used as the needle length. Default 0.92. |
| Pegged color | `level > 0.92` in `render_needle_rows` | Input level at which the needle flips from white to red. |

The installed `.wasm` file is compiled. Change the constants, then build and install your own file. The build needs Rust with the WebAssembly target (`rustup target add wasm32-unknown-unknown`).

```sh
cliamp plugins build .
cliamp plugins install ./vu-meter.wasm
```

### cliamp 2.5

The plugin is a single Lua file. Edit `~/.config/cliamp/plugins/vu-meter.lua` after installing:

| What | Where | Effect |
|------|-------|--------|
| Max swing angle | `SWING_DEG` | Maximum tilt from vertical at full level. Default 60. Wider meters reach this; narrower meters cap earlier so the tip stays inside the canvas. |
| Needle area height | `NEEDLE_CELL_H` | Number of braille rows for the needle. Default 3. Increase for a taller meter, decrease for a flatter one. |
| Meter widths | `METER_WIDTHS` | Candidate cells per meter, widest first. The picker chooses the widest that fits the panel. |
| Min gap | `MIN_GAP` | Minimum spaces between adjacent meters. Lower to fit wider meters in a narrow panel, raise for clearer separation. |
| Needle length fraction | `pivotSubY * 0.92` in `renderNeedleRows` | Fraction of canvas height used as the needle length. |
| Pegged color | `level > 0.92` | Input level at which the needle flips from white to red. |

## How it works

cliamp gives visualizer plugins 10 mono spectrum values (0.0 to 1.0) per frame. `vu-meter` draws one needle per band. Each needle is a single straight line of constant length, pivoting from the bottom center of a small braille canvas. The Bresenham line is rasterized into 2x4 sub-pixel braille cells so the diagonal stays smooth at any swing angle.

The needle length is fixed at roughly the full canvas height, and the maximum swing angle is reduced for narrow meters so the tip just reaches the side wall instead of overshooting and getting clipped. This keeps the visible needle the same length at every angle.

The cliamp 3 build scales the meters with the panel. The width of a meter bounds the height of its needle, because the tip has to reach the full swing angle inside the meter. The height of the panel bounds the needle again, and the meter then shrinks to the width that this needle needs. When the panel is high enough, the meters move into two rows of five, which doubles their width and so their height. The block sits centered in both directions. The cliamp 2.5 build always draws one row with a needle of three lines at the top of the panel.

There is no smoothing on the level: the needle follows the raw band value every frame, which keeps it responsive to fast transients.

The visualization is symmetric (each meter sits next to the next) and not stereo: the plugins do not have access to separate L/R channels.

The colors are ANSI 16-color codes, so the terminal theme supplies the actual RGB values. The cliamp 3 build returns each frame as text with ANSI escapes rather than as a cell buffer, because the cell buffer sets an explicit background color on every cell. The text keeps the terminal's own background.

## Requirements

- cliamp 3 for `vu-meter.wasm`, or cliamp 2.5 for `vu-meter.lua`
- A terminal with ANSI color support and Unicode braille glyphs (effectively every modern terminal)

## Related plugins

- [AlexZeitler/cliamp-plugin-led-burst](https://github.com/AlexZeitler/cliamp-plugin-led-burst) - Stereo LED matrix that bursts outward from a center divider, with green / yellow / red tiers and peak hold.
- [AlexZeitler/cliamp-plugin-block-burst](https://github.com/AlexZeitler/cliamp-plugin-block-burst) - Nested LED pyramid where each tier responds to a different frequency range.
- [AlexZeitler/cliamp-plugin-reverb](https://github.com/AlexZeitler/cliamp-plugin-reverb) - Horizontal LED matrix inspired by vintage HiFi reverberation graphic displays, with quad-symmetric bars pulsing outward.

## License

MIT - see [LICENSE](LICENSE).
