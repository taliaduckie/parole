"""Print steady-frame Praat medians for the WAVs made by praat_comparison."""

import math
from pathlib import Path
from statistics import median
import sys

import parselmouth


def summarize(values):
    values = list(values)
    defined = [v for v in values if math.isfinite(v) and v > 0]
    midpoint = f"{median(defined):.1f}" if defined else "NA"
    return f"{midpoint} ({len(defined)}/{len(values)})"


def main(directory):
    print(f"Praat {parselmouth.PRAAT_VERSION} via Parselmouth {parselmouth.__version__}")
    print("Clip\tF0 Hz\tF1 Hz\tF2 Hz\tF3 Hz")
    for name in ("low-vowel", "high-vowel", "silence"):
        sound = parselmouth.Sound(str(directory / f"{name}.wav"))
        pitch = sound.to_pitch_ac(pitch_floor=75.0, pitch_ceiling=600.0)
        formants = sound.to_formant_burg(maximum_formant=5500.0)
        f0 = summarize(
            f for t, f in zip(pitch.xs(), pitch.selected_array["frequency"])
            if 0.25 <= t <= 0.75
        )
        times = [t for t in formants.xs() if 0.25 <= t <= 0.75]
        others = [summarize(formants.get_value_at_time(n, t) for t in times) for n in (1, 2, 3)]
        print(name, f0, *others, sep="\t")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Pass the directory containing the generated comparison WAVs.")
    main(Path(sys.argv[1]))
