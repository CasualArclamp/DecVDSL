# How to use DecVDSL

## Window

| Part | Contents |
|---|---|
| All bands | The level from 0.5 to 17.7 MHz. VDSL2 bands are orange. Click to move the live band. |
| Tone map | The level of each tone. The colour shows the modulation. A red triangle is a disturbed tone. |
| Symbol SNR | The quality of the symbols of each tone |
| Waterfall | The live band, with the same frequency axis as the tone map |
| Level and SNR | One point each 10 s. **Save CSV** saves the points. |
| Line | The clock, the band, the gross bit rate, the sync symbol and vectoring |
| Events | Each change of modulation with its time |
| Tone | The last 4000 symbols of one tone, or of all tones of one modulation |
| Superframe | 257 symbols in each row. The sync symbol makes a column. |

## Select a tone

Use one of these methods:

- Click the tone map, the SNR graph or the waterfall.
- Push the left or right arrow key. With Shift, the step is 10 tones.
- Type the number and push Enter.

## The lamp

| Text | Meaning |
|---|---|
| VDSL2 LOCK | The guard time and the sync symbol are found |
| CLOCK ONLY | The guard time is found, but not the sync symbol |
| NO VDSL2 | No VDSL2 signal in the live band |
| OVERLOAD | The gain is too high. Select a lower gain. |

## Read the values correctly

- Levels are relative dB. The receiver has no calibration.
- The clock error includes the error of the receiver. Type the error of your receiver in **ppm**.
- "Unclear" means more than 16 states, a weak tone or a disturbed tone.
- The gross bit rate is before error correction. It is for one band only.
- A dip shows a loss at one frequency. It does not prove a cause.

## Recordings

- **Record** saves `.u8` (246 MB each minute) or WAV (492 MB each minute). It stops at the size that you set.
- Keep the centre frequency in the file name, for example `11.3MHz.u8`.
- You can open all steps of a scan at the same time.

## Command line

```
decvdsl scan [--fast] [--ppm P] [--csv FILE] [--html FILE]
decvdsl read FILE... [--csv FILE] [--html FILE]
decvdsl record MHZ SECONDS FILE [--ppm P]
```
