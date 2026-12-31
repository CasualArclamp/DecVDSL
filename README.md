# DecVDSL

[![release](https://img.shields.io/github/v/release/CasualArclamp/DecVDSL?logo=github&label=release)](https://github.com/CasualArclamp/DecVDSL/releases/latest) [![downloads](https://img.shields.io/github/downloads/CasualArclamp/DecVDSL/total?logo=github&label=downloads)](https://github.com/CasualArclamp/DecVDSL/releases)

DecVDSL measures the VDSL2 broadband signal that leaks from a telephone line.
It receives with an RTL-SDR Blog V4 and never transmits.

**Limit:** DecVDSL is a line analyser. It does not decode traffic.

![DecVDSL with a real line](docs/decvdsl.png)

It shows:

- The level, the modulation and the symbol SNR of each tone
- The upstream and downstream bands, dips, and tones that a radio station disturbs
- The constellations at 60 Hz, a waterfall and the superframe
- The symbol clock, the sync symbol and vectoring
- The level and the SNR with time, and the modulation changes

## Start

1. Connect the RTL-SDR and an HF antenna.
2. Start `decvdsl-gui`.
3. Click **Start**. The scan from 0.5 to 17.7 MHz takes about 40 s.

The receiver then stays on the strongest VDSL2 band. **Open** reads `.u8` and
I/Q WAV recordings. The app saves pictures, a tone table and a report of one page.

See [how to use it](docs/USE.md) and [the design](docs/DESIGN.md).

## Build

```
cargo build --release
```

Licence: GPL-3.0-or-later. Made by CasualArclamp.
