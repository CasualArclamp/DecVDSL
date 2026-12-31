# DecVDSL design

DecVDSL receives the radio leakage of a VDSL2 telephone line with an SDR. It
measures the tones of the line and shows them. It only receives.

This document holds the agreed scope, the method and the plan. Change it when
a decision changes.

Each number has one of these labels:

- **decided**: Arclamp selected it in the question round of 2026-12-31.
- **measured**: from the recordings of 2026-12-31 (RTL-SDR Blog V4, HF antenna).
- **derived**: the arithmetic is shown.
- **target**: a goal that the tests must confirm.
- **draft**: a first value that a measurement can change.

## 1. Limit

DecVDSL is a line analyser. It is not a traffic decoder.

- The modem does not send the service ID (AVC ID).
- The MAC address and the traffic need all bands, both directions and the
  start-up settings of the line.
- A tool that reads traffic could also read the line of a neighbour.

The About page and the README state this limit in one line.

## 2. Decisions

All items in this section are **decided**.

### Scope

| Item | Decision |
|---|---|
| Main job | Line analyser |
| Users | Arclamp first, then the public |
| Cause of a leak | The app shows data only. It does not suggest a cause. |
| Leak finder | None |
| Rain data | None |
| Log files | None. A graph on the screen, and a button that saves it as CSV. |
| Fault report | One page, HTML |
| Handshake view | Version 0.2.0 |

### Receiver and scan

| Item | Decision |
|---|---|
| Receiver | RTL-SDR Blog V4. Other receivers come later. |
| Scan range | 0.5 to 17.7 MHz |
| Scan speed | 3 s for each step. A fast scan has 1 s for each step. |
| Gain | A fixed gain for each step, no AGC. The map is corrected for the gain. Overload has a mark. |
| After the scan | The receiver stays on the strongest VDSL2 band |
| Level | Relative dB |
| Clock error | The user types a ppm value |

### Tone map

| Item | Decision |
|---|---|
| Main graph | Level of each tone. The colour shows the bits. |
| Second graph | Symbol SNR of each tone |
| Band plan | Automatic, 998 or 997. The user can change it. |
| Modulation | Off, BPSK, QPSK, 8-point and 16-QAM. Above that: "more states or too weak". |
| Dips | Automatic marks with centre, depth and width |
| Disturbance | A mark on each disturbed tone, and the name of the radio band |
| Two scans | No comparison |
| Bit rate | Gross rate of the visible tones, with the label "before error correction, this band only" |

### Symbols and frames

| Item | Decision |
|---|---|
| Constellation | One large and eight small, equalised symbols, 1 px dots |
| Symbols | The last 4000 (1 s), at 60 Hz, no fade |
| Tone selection | A click on the map, the arrow keys, or a typed number |
| All tones | A second mode shows all tones of one modulation together |
| Superframe picture | 257 symbols in each row, for the selected tone |
| Sync symbol | Position, strength, and each change of the pattern with its time |
| Two lines | A warning and the symbol clocks. The lines are not separated. |
| Events | Modulation changes |
| Level graph | One point each 10 s. No full scans during this time. |

### Window, files and work

| Item | Decision |
|---|---|
| Layout | All views in one window. Arclamp selected mockup 4: map, SNR and waterfall on one frequency axis. |
| Look | DecSAT look, 1920 x 1080 and larger |
| Recordings | Opens and saves `.u8` and I/Q WAV, with a size limit |
| Exports | PNG, CSV tone table, HTML report |
| Systems | Windows and Linux. A window and a small CLI. |
| Licence | GPL-3.0-or-later |
| Shared code | `decsig-radio` from a fixed DecSIG commit. The VDSL2 reader is a copy that changes here. |
| Tests | A generator on GitHub Actions. Recordings on the PC of Arclamp only. |
| Repo | Local git, then a private GitHub repo after approval. Public at the first release. |

## 3. The signal

| Value | Number | Source |
|---|---|---|
| Tone spacing | 4312.5 Hz | ITU-T G.993.2 |
| Symbol rate | 4000 Bd | ITU-T G.993.2 |
| Symbol rate, received | 3999.92 Bd, thus about -22 ppm | measured, with the receiver error included |
| Guard time | About 18 us | derived: 1/4000 s - 1/4312.5 s = 18.1 us |
| Superframe | 256 data symbols and 1 sync symbol | ITU-T G.993.2, measured |
| Strong upstream band | Tones 2119 to 2773, 9.138 to 11.959 MHz | measured |
| Tones in this band | 449 QPSK, 160 BPSK | measured |
| Symbol SNR | 8 to 16 dB for most tones | measured |
| Gross rate of this band | 4.23 Mbit/s | derived: (449 x 2 + 160) x 4000 |

The band near 5.0 MHz is weak. No clear downstream signal was found.

## 4. Method

### Scan

1. Set the centre frequency and the gain of the step.
2. Remove the samples that arrive while the tuner settles.
3. Record 3 s.
4. Measure the level of each tone place and the strength of the guard time.
5. Go to the next step. The steps have a distance of 1.7 MHz (draft).
6. Join the steps. The common tones of two steps give the difference in level.

The range needs 11 steps (derived: 17.2 MHz / 1.7 MHz = 10.1, rounded up).
The scan thus takes about 33 s, plus the time to tune.

The reader must use a continuous stream. A lost block of samples moves the
symbol clock, and the measurement of that step is then incorrect.

### Live band

The V4 sees about 2 MHz, thus not all of the strong band (2.8 MHz). The live
views show the part round the selected tone. A click on a tone out of this
part moves the receiver. The graph of all bands keeps the last scan values, and
a frame shows the live part.

1. The guard time gives the symbol clock and the place of the tones.
2. One FFT for each symbol gives all tones together. DecSIG uses a slow sum for
   each tone, which is correct for 9 tones but not for 400.
3. A phase tracker for each tone removes the slow turn.
4. The fourth-power and second-power phase sums identify QPSK and BPSK.
   A fit to the ideal points identifies the 8-point and 16-QAM modulations.
5. The sync symbol proves that the signal is VDSL2.

The modem restarts the phase of each tone with each symbol. Between two symbols,
all tones thus turn by a common angle that the frequency gives.

The sync symbol of the real line changes with a pilot sequence on most tones.
This is vectoring (ITU-T G.993.5). The flag tones 10n + 1 and 10n + 7 do not
follow this sequence, thus the app counts pattern changes on these tones only.

A tone has a modulation name only when the fit is clear. If not, the app shows
"more states or too weak". 16-QAM is near the limit of the present signal, thus
only the generator can test it now.

### Level graph

Each 10 s, the app adds the mean level and the mean symbol SNR of the live
band. Points from before and after a frequency change are not joined.

### Handshake (version 0.2.0)

A modem that starts can send a G.994.1 handshake. The upstream tones of set V43
are 944, 972 and 999, thus 4071.0, 4191.75 and 4308.2 kHz. The button "Wait for
restart" keeps the receiver there. The view shows the time, the frames with a
correct check sum, the chipset maker and the raw bytes.

This reader works in simulation only. It is not proven, because no real restart
was recorded.

## 5. Safety and privacy

- The app never transmits, and never switches the bias tee on.
- If a different program uses the receiver, the app says so and stops.
- The app does not use the network.
- Recordings stay on the PC and are never committed.
- The raw bits of a tone are not shown or saved. The superframe picture shows
  symbol states only.

## 6. Crates

| Crate | Contents | Start point |
|---|---|---|
| `decvdsl-core` | Reader, scan, tone map, events, generator | `vdsl.rs` of DecSIG |
| `decvdsl-cli` | Scan, read a file, write CSV | New |
| `decvdsl-gui` | The window, with an About page | `look.rs`, `views.rs`, `about.rs` |
| `decsig-radio` | V4 driver, a git dependency | DecSIG |

## 7. Tests

| Test | Pass value |
|---|---|
| Generator, tones with known modulation at 12 dB | All BPSK and QPSK names correct (target) |
| Generator, dip and disturbing station | Each has a mark, no false marks (target) |
| Noise and radio stations without VDSL2 | No VDSL2 name (target) |
| Recordings of 2026-12-31 | 469 QPSK and 160 BPSK tones (measured). DecSIG gave 449 and 160. All 449 agree, and 157 of the 160. The other 3 are unclear here. |
| V4 scan of 2026-12-31 | 462 QPSK, 155 BPSK, dip at 10.47 MHz, 40 s (measured) |
| Live views, one hour | No lost samples, less than 25 % of one CPU core (target). A 15 s test used 44 % (measured), thus the load target is not met. |

## 8. Plan

| Version | Contents |
|---|---|
| M1 | Core reader, generator, CLI on recordings |
| M2 | V4 scan and joined map |
| M3 | Window with the selected layout |
| 0.1.0 | Level graph, recordings, exports, report, About page |
| 0.2.0 | Handshake view, after a real restart decodes |
| Later | Other receivers |

## 9. Open

- The weak band near 5 MHz gives a clock but no tone names.
- The CPU load is above the target. The drawing at 60 Hz uses the largest part.
- The one-hour test of the live views is not done.
- 16-QAM and two lines are tested with the generator only.
- The app does not record "signal lost" as an event, because only modulation
  changes were selected. The level graph shows such a gap.
