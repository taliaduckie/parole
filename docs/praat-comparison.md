# Compare a few steady clips with Praat

This is a diagnostic, not a pass/fail equivalence test. It uses generated
audio; no speech, recordings, or downloads are required for the Parole side.
Parole reports median Hz and defined / eligible frames from 0.25–0.75 s.
It uses the same WAV loader and pitch/formant functions as the app.

```sh
out=$(mktemp -d)
cargo run --locked --example praat_comparison -- "$out"
```

Use an empty directory. Keep the resulting WAVs for comparison; the example
will not replace existing fixtures.

- **low-vowel.wav**: 125 Hz periodic source, resonators at 500/1450/2600 Hz.
- **high-vowel.wav**: 200 Hz periodic source, resonators at 320/2180/3100 Hz.
- **silence.wav**: a negative control; log missing values rather than zero Hz.

The resonator settings describe how the clips are made. They are not asserted
to equal the estimated formants.

## Run the Praat reference

The optional script uses Praat through Parselmouth, without installing a Rust
or runtime dependency for Parole. To repeat the reference run:

```sh
python3 -m venv /tmp/parole-praat-comparison
/tmp/parole-praat-comparison/bin/pip install praat-parselmouth==0.4.7
/tmp/parole-praat-comparison/bin/python examples/praat_reference.py "$out"
```

The reference script prints the embedded Praat version and the same summary
format. A zero pitch or nonfinite value counts as undefined.

## Or compare with the Praat GUI

In the Objects window, open each WAV with **Open → Read from file…**. Select
the Sound, use **To Pitch (raw autocorrelation)…** (the equivalent may be
labeled **To Pitch (ac)…** in older versions), and set a 75 Hz floor and 600 Hz
ceiling. Keep other settings at their defaults and record the Praat version.
For the Pitch object, use **Get quantile…** over 0.25–0.75 s, quantile 0.5,
unit Hertz. Record undefined separately from numerical estimates.

Select the same Sound and use **To Formant (burg)…**: automatic time step,
5 formants, 5500 Hz ceiling, 0.025 s window length and 50 Hz pre-emphasis.
On the Formant object, query the quantile at 0.5 for formants 1, 2, and 3 over
0.25–0.75 s in Hertz. Write down the two sets of values and call out missing
tracks, octave differences, or swapped formants instead of averaging them
into one score.

Windowing, frame times, thresholds, and the formant estimators are not
identical. This check uses steady clips to make the comparison less sensitive
to frame alignment, and does not say how either program behaves near
boundaries or on natural speech. Do not adjust defaults from these three clips.
The native Mac playback, TextGrid undo/redo, and Praat save/reopen checks
are separate.

## First offline comparison

Measured on Linux with Parole at the repository's locked dependencies and
Praat 6.1.38 via Parselmouth 0.4.7. Rounded median values in Hz:

| Clip | Engine | F0 | F1 | F2 | F3 |
|---|---|---:|---:|---:|---:|
| low-vowel | Parole | 125.0 | 512.5 | 1469.2 | 2602.2 |
| low-vowel | Praat | 125.0 | 525.2 | 1443.8 | 1993.2 |
| high-vowel | Parole | 200.0 | 413.3 | 2195.2 | 3108.1 |
| high-vowel | Praat | 200.0 | 439.1 | 1955.7 | 2198.1 |
| silence | Parole | — | — | — | — |
| silence | Praat | — | — | — | — |

All central frames had estimates on the periodic clips; none did on silence.
The F0 medians agreed to the displayed precision. The F3 medians differed by
about 609 and 910 Hz on the two periodic clips. Those are disagreements
between numbered outputs, not established errors against a ground truth:
the two estimators can order or retain resonance candidates differently.
No tuning was done and no agreement on natural speech is implied.
