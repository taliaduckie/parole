//! Offline comparison fixtures and Parole measurements; see docs/praat-comparison.md.

use std::{f32::consts::TAU, path::PathBuf};

use anyhow::Result;
use parole::{
    audio::{encoder::write_wav_mono_f32, loader::load_audio},
    dsp::{formants, pitch},
};

const RATE: u32 = 16_000;

fn periodic_with_resonances(f0: usize, peaks: [(f32, f32); 3]) -> Vec<f32> {
    let period = RATE as usize / f0;
    let mut wave: Vec<f32> = (0..RATE as usize)
        .map(|i| if i % period == 0 { 1.0 } else { 0.0 })
        .collect();
    for (frequency, bandwidth) in peaks {
        let radius = (-std::f32::consts::PI * bandwidth / RATE as f32).exp();
        let feedback = 2.0 * radius * (TAU * frequency / RATE as f32).cos();
        let (mut last, mut older) = (0.0, 0.0);
        for x in &mut wave {
            let y = *x + feedback * last - radius * radius * older;
            older = last;
            last = y;
            *x = y;
        }
    }
    let peak = wave.iter().map(|x| x.abs()).fold(0.0, f32::max);
    if peak > 0.0 {
        for x in &mut wave {
            *x *= 0.8 / peak;
        }
    }
    wave
}

fn summarize(values: impl Iterator<Item = Option<f32>>) -> String {
    let mut total = 0;
    let mut defined: Vec<_> = values
        .inspect(|_| total += 1)
        .flatten()
        .filter(|x| x.is_finite())
        .collect();
    defined.sort_by(f32::total_cmp);
    let count = defined.len();
    if count == 0 {
        format!("NA (0/{total})")
    } else {
        let median = (defined[(count - 1) / 2] + defined[count / 2]) / 2.0;
        format!("{median:.1} ({count}/{total})")
    }
}

fn main() -> Result<()> {
    let directory: PathBuf = std::env::args_os()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("Supply an output directory for comparison fixtures"))?
        .into();
    std::fs::create_dir_all(&directory)?;

    let steady = |time: f64| (0.25..=0.75).contains(&time);
    let clips = [
        (
            "low-vowel",
            periodic_with_resonances(125, [(500.0, 70.0), (1450.0, 90.0), (2600.0, 130.0)]),
        ),
        (
            "high-vowel",
            periodic_with_resonances(200, [(320.0, 70.0), (2180.0, 100.0), (3100.0, 130.0)]),
        ),
        ("silence", vec![0.0; RATE as usize]),
    ];
    println!("Clip\tF0 Hz\tF1 Hz\tF2 Hz\tF3 Hz");
    for (name, samples) in clips {
        let path = directory.join(format!("{name}.wav"));
        anyhow::ensure!(!path.exists(), "Fixture already exists: {}", path.display());
        write_wav_mono_f32(&path, &samples, RATE)?;
        let audio = load_audio(&path)?;
        let pitch = pitch::extract(&audio, pitch::PitchSettings::default());
        let formants = formants::extract(&audio, formants::FormantSettings::default());
        let f0 = summarize(
            pitch
                .frames
                .iter()
                .enumerate()
                .filter_map(|(index, frame)| steady(pitch.frame_to_sec(index)).then_some(*frame)),
        );
        let formant = |pick: fn(&formants::FormantFrame) -> Option<f32>| {
            summarize(
                formants
                    .frames
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| steady(formants.frame_to_sec(*index)))
                    .map(|(_, frame)| pick(frame)),
            )
        };
        println!(
            "{name}\t{f0}\t{}\t{}\t{}",
            formant(|f| f.f1),
            formant(|f| f.f2),
            formant(|f| f.f3)
        );
    }
    Ok(())
}
