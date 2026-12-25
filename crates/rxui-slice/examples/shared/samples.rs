//! Files with the times of several runs, and one table of them.
use super::meter::percentile;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    io,
    path::{Path, PathBuf},
};

const LOADS: [(&str, &str); 3] = [
    ("video", "video at 60 pictures per second, and input"),
    ("input", "input only"),
    ("every", "a change on each refresh, and input"),
];

type Samples = BTreeMap<String, Vec<f64>>;

/// Writes one line per name.
pub fn write(file: &Path, all: &BTreeMap<&'static str, Vec<f64>>) -> io::Result<()> {
    let mut text = String::new();
    for (name, values) in all {
        text.push_str(name);
        for value in values {
            write!(text, " {value:.4}").expect("a string has room");
        }
        text.push('\n');
    }
    std::fs::write(file, text)
}
fn read(file: &Path) -> io::Result<Samples> {
    let text = std::fs::read_to_string(file)?;
    let lines = text.lines().map(|line| {
        let mut words = line.split(' ');
        let name = words.next().unwrap_or_default().to_owned();
        (name, words.filter_map(|w| w.parse().ok()).collect())
    });
    Ok(lines.collect())
}
/// Milliseconds, or a dash.
fn ms(value: f64) -> String {
    if value.is_nan() {
        "-".into()
    } else {
        format!("{value:.1}")
    }
}

/// Reads files with names as `video.metal.1`: the load, the version and the round.
pub fn table(directory: &Path) -> io::Result<String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(directory)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<io::Result<_>>()?;
    files.sort();
    let name = |file: &Path| {
        let name = file.file_name()?.to_str()?;
        name.split('.').nth(1).map(str::to_owned)
    };
    let versions: BTreeSet<String> = files.iter().filter_map(|f| name(f)).collect();
    let mut text = String::new();
    for (load, title) in LOADS {
        let heads = [
            "version", "input", "rounds", "95%", "most", "refr.", "video", "95%", "commit", "gap",
            "95%", "uneven", "fps", "lost", "pics", "left", "work", "wait95", "most", "idle",
        ];
        writeln!(text, "== {title}").expect("a string has room");
        line(&mut text, &heads.map(String::from));
        for version in &versions {
            let start = format!("{load}.{version}.");
            let named = files.iter().filter(|file| {
                let name = file.file_name().and_then(|n| n.to_str());
                name.is_some_and(|n| n.starts_with(&start))
            });
            let runs = named.map(|f| read(f)).collect::<io::Result<Vec<_>>>()?;
            if runs
                .iter()
                .all(|run| run.get("gap").is_none_or(Vec::is_empty))
            {
                writeln!(text, "{version:<14} no frame was on the screen").expect("as above");
                continue;
            }
            line(&mut text, &row(version, &runs));
        }
        text.push('\n');
    }
    Ok(text)
}
fn row(version: &str, runs: &[Samples]) -> [String; 20] {
    let all = |name: &str| -> Vec<f64> {
        let values = runs.iter().filter_map(|run| run.get(name));
        values.flatten().copied().collect()
    };
    let part = |name: &str, part: f64| percentile(&mut all(name), part);
    let sum = |name: &str| format!("{:.0}", all(name).iter().sum::<f64>());
    let rounds = runs.iter().map(|run| {
        let mut values = run.get("input").cloned().unwrap_or_default();
        ms(percentile(&mut values, 0.5))
    });
    let refresh = part("refresh", 0.5);
    let gaps = all("gap");
    let middle = part("gap", 0.5);
    let uneven = gaps.iter().filter(|g| (*g - middle).abs() > refresh / 2.);
    let uneven = uneven.count() as f64 / gaps.len() as f64 * 100.;
    let fps = gaps.len() as f64 / gaps.iter().sum::<f64>() * 1e3;
    [
        version.to_owned(),
        ms(part("input", 0.5)),
        rounds.collect::<Vec<_>>().join("/"),
        ms(part("input", 0.95)),
        ms(part("input", 1.)),
        ms(part("input", 0.5) / refresh),
        ms(part("picture", 0.5)),
        ms(part("picture", 0.95)),
        ms(part("commit", 0.5)),
        ms(middle),
        ms(part("gap", 0.95)),
        format!("{uneven:.0}%"),
        format!("{fps:.0}"),
        sum("lost"),
        sum("lost-pictures"),
        sum("left-out"),
        format!("{:.2}", part("work", 0.5) / 1e3),
        format!("{:.2}", part("blocked", 0.95)),
        format!("{:.2}", part("blocked", 1.)),
        sum("idle-wakes"),
    ]
}
fn line(text: &mut String, cells: &[String; 20]) {
    let [name, input, rounds, rest @ ..] = cells;
    write!(text, "{name:<14}{input:>6}{rounds:>12}").expect("a string has room");
    for cell in rest {
        write!(text, "{cell:>7}").expect("as above");
    }
    text.push('\n');
}
