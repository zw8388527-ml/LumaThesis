use super::{md, pretty};
use anyhow::{Result, ensure};
use regex::Regex;
use serde::Serialize;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Revision {
    /// Original manuscript (TXT, Markdown, TeX or DOCX).
    original: PathBuf,
    revised: PathBuf,
    #[arg(long, default_value_t = 0.82)]
    unchanged_threshold: f64,
    #[arg(long, default_value_t = 0.25)]
    new_threshold: f64,
    #[arg(long)]
    json: bool,
    #[arg(long)]
    markdown: bool,
}

struct Paragraph {
    preview: String,
    canonical: Vec<char>,
    tokens: HashSet<String>,
}

fn normalize(path: &Path) -> Result<String> {
    let mut text = crate::documents::text(path)?
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    match path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
        .as_str()
    {
        "tex" => {
            text = text
                .lines()
                .map(|line| {
                    let i = line
                        .match_indices('%')
                        .find(|(i, _)| !line[..*i].ends_with('\\'))
                        .map_or(line.len(), |(i, _)| i);
                    &line[..i]
                })
                .collect::<Vec<_>>()
                .join("\n");
            for (pat, to) in [
                (
                    r"\\(?:section|subsection|subsubsection)\*?\{([^{}]*)\}",
                    "\n\n$1\n\n",
                ),
                (
                    r"\\(?:caption|label|includegraphics)(?:\[[^\]]*\])?\{[^{}]*\}",
                    " ",
                ),
                (
                    r"\\(?:cite\w*|ref|autoref|cref|Cref|eqref)\*?(?:\[[^\]]*\]){0,2}\{[^{}]*\}",
                    " [REF] ",
                ),
            ] {
                text = Regex::new(pat)?.replace_all(&text, to).into_owned()
            }
            for env in [
                "figure", "figure*", "table", "table*", "equation", "align", "align*",
            ] {
                let env = regex::escape(env);
                let pat = format!(r"(?s)\\begin\{{{env}\}}.*?\\end\{{{env}\}}");
                text = Regex::new(&pat)?.replace_all(&text, " ").into_owned()
            }
            text = Regex::new(r"\\[a-zA-Z]+\*?(?:\[[^\]]*\])?|[{}]")?
                .replace_all(&text, " ")
                .into_owned();
        }
        "md" | "markdown" => {
            for (pat, to) in [
                (r"(?s)\x60{3}.*?\x60{3}", " "),
                (r"\x60[^\x60]*\x60", " "),
                (r"!\[[^\]]*\]\([^)]+\)", " "),
                (r"\[([^\]]+)\]\([^)]+\)", "$1"),
            ] {
                text = Regex::new(pat)?.replace_all(&text, to).into_owned()
            }
        }
        _ => {}
    }
    Ok(text)
}

struct Canonicalizer {
    refs: Regex,
    canon: Regex,
}

impl Canonicalizer {
    fn new() -> Result<Self> {
        Ok(Self {
            refs: Regex::new(r"\[[^\]]+\]")?,
            canon: Regex::new(r"[a-z0-9]+|\p{Han}")?,
        })
    }
    fn paragraph(&self, cleaned: &str) -> Paragraph {
        let preview = if cleaned.chars().count() <= 180 {
            cleaned.to_owned()
        } else {
            cleaned.chars().take(177).collect::<String>() + "..."
        };
        let lowered = cleaned.to_lowercase();
        let stripped = self.refs.replace_all(&lowered, " ");
        let tokens: Vec<_> = self
            .canon
            .find_iter(&stripped)
            .map(|m| m.as_str())
            .collect();
        Paragraph {
            preview,
            canonical: tokens.join(" ").chars().collect(),
            tokens: tokens.into_iter().map(String::from).collect(),
        }
    }
}

pub(crate) fn similarity(a: &str, b: &str) -> Result<f64> {
    let canon = Canonicalizer::new()?;
    Ok(Matcher::new(&canon.paragraph(b)).score(&canon.paragraph(a)))
}

fn paragraphs(path: &Path) -> Result<Vec<Paragraph>> {
    let text = normalize(path)?;
    let blank = Regex::new(r"\n\s*\n+")?;
    let words = Regex::new(r"[A-Za-z]+|\d+(?:\.\d+)?|\p{Han}")?;
    let canon = Canonicalizer::new()?;
    let mut result = vec![];
    for p in blank.split(&text) {
        if words.find_iter(p).take(8).count() < 8 {
            continue;
        }
        let cleaned = p.split_whitespace().collect::<Vec<_>>().join(" ");
        result.push(canon.paragraph(&cleaned));
    }
    Ok(result)
}

// Match the upstream SequenceMatcher ratio. Split around each longest matching
// block, choosing the earliest pair on ties. Popular characters can extend a
// block but cannot seed one for paragraphs of at least 200 characters.
struct Matcher<'a> {
    b: &'a Paragraph,
    positions: HashMap<char, Vec<usize>>,
}
impl<'a> Matcher<'a> {
    fn new(b: &'a Paragraph) -> Self {
        let mut positions: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, &c) in b.canonical.iter().enumerate() {
            positions.entry(c).or_default().push(i)
        }
        let len = b.canonical.len();
        if len >= 200 {
            positions.retain(|_, v| v.len() <= len / 100 + 1)
        }
        Self { b, positions }
    }

    fn ratio(&self, a: &[char]) -> f64 {
        let b = &self.b.canonical;
        let mut stack = vec![(0, a.len(), 0, b.len())];
        let mut count = 0;
        let mut runs = vec![(0, 0); b.len() + 1];
        while let Some((lo, hi, left, right)) = stack.pop() {
            let (mut ai, mut bi, mut len) = (lo, left, 0);
            // Record the row for each suffix to avoid clearing a full matrix.
            runs[left..=right].fill((0, 0));
            for (i, c) in a.iter().enumerate().take(hi).skip(lo) {
                let Some(js) = self.positions.get(c) else {
                    continue;
                };
                let mut previous = (0, 0);
                let mut prev_index = usize::MAX;
                for &j in &js[js.partition_point(|&j| j < left)..] {
                    if j >= right {
                        break;
                    }
                    let (row, run) = if j == prev_index { previous } else { runs[j] };
                    let size = if row == i { run + 1 } else { 1 };
                    previous = runs[j + 1];
                    prev_index = j + 1;
                    runs[j + 1] = (i + 1, size);
                    if size > len {
                        ai = i + 1 - size;
                        bi = j + 1 - size;
                        len = size;
                    }
                }
            }
            while ai > lo && bi > left && a[ai - 1] == b[bi - 1] {
                ai -= 1;
                bi -= 1;
                len += 1
            }
            while ai + len < hi && bi + len < right && a[ai + len] == b[bi + len] {
                len += 1
            }
            if len == 0 {
                continue;
            }
            count += len;
            if ai > lo && bi > left {
                stack.push((lo, ai, left, bi))
            }
            if ai + len < hi && bi + len < right {
                stack.push((ai + len, hi, bi + len, right))
            }
        }
        2.0 * count as f64 / (a.len() + b.len()) as f64
    }

    fn score(&self, a: &Paragraph) -> f64 {
        if self.b.canonical.is_empty() || a.canonical.is_empty() {
            return 0.0;
        }
        if a.canonical == self.b.canonical {
            return 1.0;
        }
        let overlap = a.tokens.intersection(&self.b.tokens).count();
        let jaccard = overlap as f64 / (a.tokens.len() + self.b.tokens.len() - overlap) as f64;
        round4(self.ratio(&a.canonical) * 0.65 + jaccard * 0.35)
    }
}

fn round4(n: f64) -> f64 {
    (n * 1e4).round_ties_even() / 1e4
}

#[derive(Serialize)]
struct Match<'a> {
    revised_index: usize,
    original_index: Option<usize>,
    similarity: f64,
    revised_preview: &'a str,
    original_preview: &'a str,
}

impl Revision {
    pub fn run(self) -> Result<bool> {
        ensure!(
            (0.0..=1.0).contains(&self.unchanged_threshold)
                && (0.0..=self.unchanged_threshold).contains(&self.new_threshold),
            "expected 0 <= new threshold <= unchanged threshold <= 1"
        );
        let orig = paragraphs(&self.original)?;
        let rev = paragraphs(&self.revised)?;
        let mut matches = vec![];
        let mut best_per_original = vec![0.0_f64; orig.len()];
        for (j, b) in rev.iter().enumerate() {
            let matcher = Matcher::new(b);
            let mut row = Match {
                revised_index: j + 1,
                original_index: None,
                similarity: 0.0,
                revised_preview: &b.preview,
                original_preview: "",
            };
            for (i, a) in orig.iter().enumerate() {
                let score = matcher.score(a);
                best_per_original[i] = best_per_original[i].max(score);
                if score > row.similarity {
                    row.similarity = score;
                    row.original_index = Some(i + 1);
                    row.original_preview = &a.preview
                }
            }
            matches.push(row)
        }
        let same = matches
            .iter()
            .filter(|m| m.similarity >= self.unchanged_threshold)
            .count();
        let new = matches
            .iter()
            .filter(|m| m.similarity < self.new_threshold)
            .count();
        let deleted = best_per_original
            .iter()
            .filter(|&&s| s < self.new_threshold)
            .count();
        let ratio = |x: usize, y: usize| round4(x as f64 / y.max(1) as f64);
        let (sr, nr, dr) = (
            ratio(same, rev.len()),
            ratio(new, rev.len()),
            ratio(deleted, orig.len()),
        );
        let heavy = nr > 0.35 && dr < 0.15;
        let shallow = sr > 0.35;
        if self.json {
            let summary = json!({"original_paragraphs":orig.len(),"revised_paragraphs":rev.len(),"near_identical_revised":same,"mostly_new_revised":new,"likely_deleted_original":deleted,"near_identical_ratio":sr,"mostly_new_ratio":nr,"likely_deleted_ratio":dr,"addition_heavy":heavy,"shallow_warning":shallow});
            print!("{}", pretty(&json!({"summary":summary,"matches":matches}))?);
        } else {
            let yes = |b| if b { "yes" } else { "no" };
            println!(
                "# Revision Audit\n\n- Original paragraphs: {}\n- Revised paragraphs: {}",
                orig.len(),
                rev.len()
            );
            println!(
                "- Near-identical revised paragraphs: {same} ({:.1}%)\n- Mostly new revised paragraphs: {new} ({:.1}%)\n- Likely deleted original paragraphs: {deleted} ({:.1}%)",
                sr * 100.,
                nr * 100.,
                dr * 100.
            );
            println!(
                "- Addition-heavy: {}\n- Shallow-warning: {}",
                yes(heavy),
                yes(shallow)
            );
            for desc in [true, false] {
                let label = if desc { "Highest" } else { "Lowest" };
                println!(
                    "\n## {label} Similarity Revised Paragraphs\n\n| Revised Para | Original Para | Similarity | Revised Preview | Original Preview |\n|---:|---:|---:|---|---|"
                );
                matches.sort_by(|a, b| {
                    if desc {
                        b.similarity.total_cmp(&a.similarity)
                    } else {
                        a.similarity.total_cmp(&b.similarity)
                    }
                });
                for row in matches.iter().take(20) {
                    println!(
                        "| {} | {} | {:.3} | {} | {} |",
                        row.revised_index,
                        row.original_index
                            .map(|i| i.to_string())
                            .unwrap_or_default(),
                        row.similarity,
                        md(row.revised_preview),
                        md(row.original_preview)
                    )
                }
            }
        }
        Ok(!shallow)
    }
}
