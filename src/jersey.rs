//! Jersey numbers: CTC decoding of an OCR output, vote accumulation and plausibility.
//!
//! The OCR network itself lives in `tools::ocr` (feature `tools`). It hands over the class
//! probabilities per time step restricted to blank + digits (`DIGIT_CLASSES` = 11 columns:
//! column 0 = CTC blank, column 1 + d = digit d), and everything else - decoding, voting,
//! confirming a number - is plain Rust here.

use std::collections::HashMap;

/// Columns per time step: blank + ten digits.
pub const DIGIT_CLASSES: usize = 11;

#[derive(Clone, Debug, Default)]
pub struct JerseyVotes {
    score: HashMap<u8, f32>,
}

impl JerseyVotes {
    pub fn add(&mut self, number: u8, conf: f32) {
        *self.score.entry(number).or_insert(0.0) += conf.clamp(0.0, 1.0);
    }

    /// Evidence fades unless it is renewed, so a different person in the same slot can overturn it.
    pub fn decay(&mut self, factor: f32) {
        for v in self.score.values_mut() {
            *v *= factor;
        }
        self.score.retain(|_, v| *v > 0.02);
    }

    /// All numbers with evidence.
    pub fn scores(&self) -> Vec<(u8, f32)> {
        let mut v: Vec<(u8, f32)> = self.score.iter().map(|(n, s)| (*n, *s)).collect();
        v.sort_by_key(|x| x.0);
        v
    }

    pub fn score_of(&self, number: u8) -> f32 {
        self.score.get(&number).copied().unwrap_or(0.0)
    }

    /// Best number if it has enough evidence and clearly beats the runner-up.
    /// `roster`: allowed numbers (empty = allow all).
    pub fn best(&self, roster: &[u8], min_score: f32, min_lead: f32) -> Option<u8> {
        let mut v: Vec<(u8, f32)> = self
            .score
            .iter()
            .filter(|(n, _)| roster.is_empty() || roster.contains(n))
            .map(|(n, s)| (*n, *s))
            .collect();
        v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let (n, s) = *v.first()?;
        let second = v.get(1).map(|x| x.1).unwrap_or(0.0);
        if s >= min_score && s - second >= min_lead { Some(n) } else { None }
    }

    /// Drop all evidence (used when the slot is taken over by someone else).
    pub fn clear(&mut self) {
        self.score.clear();
    }

    /// Scale down all evidence at once, e.g. when a lost slot is re-taken and we are not sure it is the same person.
    pub fn soften(&mut self, factor: f32) {
        self.decay(factor);
    }
}

/// Greedy CTC decoding. `probs` is `t x DIGIT_CLASSES` row-major (rows need not be normalised).
/// Returns the digit string and the mean probability of the emitted digits.
pub fn ctc_greedy(probs: &[f32], t: usize) -> (String, f32) {
    let (mut out, mut conf, mut prev) = (String::new(), Vec::new(), 0usize);
    for step in 0..t {
        let row = &probs[step * DIGIT_CLASSES..(step + 1) * DIGIT_CLASSES];
        let sum: f32 = row.iter().sum::<f32>().max(1e-9);
        let (mut best, mut bp) = (0usize, -1.0f32);
        for (i, p) in row.iter().enumerate() {
            if *p > bp {
                bp = *p;
                best = i;
            }
        }
        if best != prev && best != 0 {
            out.push((b'0' + (best as u8 - 1)) as char);
            conf.push(bp / sum);
        }
        prev = best;
    }
    let c = if conf.is_empty() { 0.0 } else { conf.iter().sum::<f32>() / conf.len() as f32 };
    (out, c)
}

/// `0..=99` from a digit string of length 1-2 (leading zero dropped: "07" -> 7). Anything else -> None.
pub fn parse_number(s: &str) -> Option<u8> {
    if s.is_empty() || s.len() > 2 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Log-likelihood of `label` (digits) under the CTC output.
pub fn ctc_loglik(probs: &[f32], t: usize, label: &[u8]) -> f64 {
    let mut ext: Vec<usize> = vec![0];
    for &d in label {
        ext.push(d as usize + 1);
        ext.push(0);
    }
    let s = ext.len();
    let lp = |step: usize, cls: usize| ((probs[step * DIGIT_CLASSES + cls] as f64) + 1e-12).ln();
    let lse = |a: f64, b: f64| if a < b { b + (1.0 + (a - b).exp()).ln() } else { a + (1.0 + (b - a).exp()).ln() };
    let neg = -1e30f64;
    let mut alpha = vec![neg; s];
    alpha[0] = lp(0, ext[0]);
    if s > 1 {
        alpha[1] = lp(0, ext[1]);
    }
    for step in 1..t {
        let mut next = vec![neg; s];
        for i in 0..s {
            let mut v = alpha[i];
            if i > 0 {
                v = lse(v, alpha[i - 1]);
            }
            if i > 1 && ext[i] != 0 && ext[i] != ext[i - 2] {
                v = lse(v, alpha[i - 2]);
            }
            next[i] = v + lp(step, ext[i]);
        }
        alpha = next;
    }
    if s > 1 { lse(alpha[s - 1], alpha[s - 2]) } else { alpha[0] }
}

/// Best roster number and its posterior among the roster (constrained decoding: far more robust than free reading).
pub fn ctc_roster(probs: &[f32], t: usize, roster: &[u8]) -> Option<(u8, f32)> {
    if roster.is_empty() || t == 0 {
        return None;
    }
    let ll: Vec<f64> = roster
        .iter()
        .map(|n| {
            let digits: Vec<u8> = n.to_string().bytes().map(|b| b - b'0').collect();
            ctc_loglik(probs, t, &digits)
        })
        .collect();
    let mx = ll.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let sum: f64 = ll.iter().map(|l| (l - mx).exp()).sum();
    let (i, _) = ll.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))?;
    Some((roster[i], ((ll[i] - mx).exp() / sum) as f32))
}

/// Evidence of one reading for **every** roster number: posterior among the roster, and whether
/// the number is only explained in part (one digit of a two-digit number visible, the other
/// hidden – a "4" fits the 34 if the roster has no 4). A partial explanation costs a fixed
/// penalty, so a full match always wins over it. Sorted best first.
pub fn roster_evidence(probs: &[f32], t: usize, roster: &[u8]) -> Vec<(u8, f32, bool)> {
    if roster.is_empty() || t == 0 {
        return Vec::new();
    }
    const PARTIAL: f64 = -1.4; // ln(0.25)
    let ll: Vec<(f64, bool)> = roster
        .iter()
        .map(|n| {
            let digits: Vec<u8> = n.to_string().bytes().map(|b| b - b'0').collect();
            let full = ctc_loglik(probs, t, &digits);
            if digits.len() < 2 {
                return (full, false);
            }
            let part = digits.iter().map(|d| ctc_loglik(probs, t, &[*d])).fold(f64::NEG_INFINITY, f64::max) + PARTIAL;
            if part > full { (part, true) } else { (full, false) }
        })
        .collect();
    let mx = ll.iter().map(|x| x.0).fold(f64::NEG_INFINITY, f64::max);
    let sum: f64 = ll.iter().map(|x| (x.0 - mx).exp()).sum();
    let mut v: Vec<(u8, f32, bool)> = roster.iter().zip(&ll).map(|(n, (l, p))| (*n, ((l - mx).exp() / sum) as f32, *p)).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v
}

/// Free reading with the confidence of its **weakest** digit (a mean hides one guessed digit).
pub fn ctc_read(probs: &[f32], t: usize) -> (String, f32) {
    let (mut out, mut conf, mut prev) = (String::new(), 1.0f32, 0usize);
    for step in 0..t {
        let row = &probs[step * DIGIT_CLASSES..(step + 1) * DIGIT_CLASSES];
        let sum: f32 = row.iter().sum::<f32>().max(1e-9);
        let (b, p) = row.iter().enumerate().fold((0usize, -1.0f32), |m, (i, x)| if *x > m.1 { (i, *x) } else { m });
        if b != prev && b != 0 {
            out.push((b'0' + (b as u8 - 1)) as char);
            conf = conf.min(p / sum);
        }
        prev = b;
    }
    let c = if out.is_empty() { 0.0 } else { conf };
    (out, c)
}

/// How often a free reading of this confidence is right. Measured on a real game (panorama 3840 px
/// wide, neighbouring readings of the same player): 94 % from 0.9 up, 80 % from 0.8, about half
/// around 0.6 and worthless below 0.5.
fn reliability(conf: f32) -> f64 {
    const P: [(f32, f64); 7] = [(0.0, 0.0), (0.4, 0.1), (0.6, 0.5), (0.75, 0.67), (0.85, 0.8), (0.95, 0.94), (1.0, 0.96)];
    let k = P.windows(2).find(|w| conf <= w[1].0).unwrap_or(&P[5..7]);
    let f = ((conf - k[0].0) / (k[1].0 - k[0].0)).clamp(0.0, 1.0) as f64;
    k[0].1 + f * (k[1].1 - k[0].1)
}

/// Votes of one reading for the live vote per slot: how likely the reading is right, shared among
/// the squad numbers it fits (a single digit counts a quarter for the two-digit numbers it is part
/// of). Empty when the reading is more likely wrong than right.
pub fn reading_votes(probs: &[f32], t: usize, squad: &[u8]) -> Vec<(u8, f32)> {
    let (s, conf) = ctc_read(probs, t);
    let r = reliability(conf);
    if r < 0.5 {
        return Vec::new();
    }
    let fit = fits(&s, squad);
    let sum: f64 = fit.iter().sum();
    let mut v: Vec<(u8, f32)> = squad.iter().zip(&fit).filter(|x| *x.1 > 0.0).map(|(n, f)| (*n, (r * f / sum) as f32)).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v
}

/// How well a free reading fits each number: 1 = the same, a quarter = one digit of two, else 0.
fn fits(s: &str, numbers: &[u8]) -> Vec<f64> {
    const PARTIAL: f64 = 0.25;
    let read = parse_number(s);
    numbers
        .iter()
        .map(|n| {
            let d = n.to_string();
            if read.is_none() { 0.0 } else if read == Some(*n) { 1.0 } else if s.len() == 1 && d.len() == 2 && d.contains(s) { PARTIAL } else { 0.0 }
        })
        .collect()
}

/// Log-likelihood ratio of one reading for each number in `numbers` against "says nothing"
/// (> 0 speaks for the number, < 0 against it). A single digit also fits the two-digit numbers it
/// is part of (the other digit hidden in a fold), at a quarter of the weight. Empty = no evidence.
pub fn reading_evidence(probs: &[f32], t: usize, numbers: &[u8]) -> Vec<(u8, f32)> {
    let (s, conf) = ctc_read(probs, t);
    let r = reliability(conf);
    if parse_number(&s).is_none() || r <= 0.0 || numbers.is_empty() {
        return Vec::new();
    }
    let fit = fits(&s, numbers);
    let sum: f64 = fit.iter().sum();
    if sum <= 0.0 {
        return Vec::new(); // a number nobody wears: a misreading, not evidence against anyone
    }
    let k = numbers.len() as f64;
    // mixture of "read correctly" and "anything"
    numbers.iter().zip(&fit).map(|(n, f)| (*n, (r * f / sum * k + (1.0 - r)).max(1e-3).ln() as f32)).collect()
}

/// Goalkeeper numbers in a roster string: a number followed directly by `g`, `gk`, `tw`, `t`, `k`, `p` or `*`
/// (goalkeeper / Torwart / keeper / portero), e.g. "1g, 4, 5, 12tw" -> `[1, 12]`. Use [`parse_roster`] for all numbers.
pub fn parse_roster_keepers(s: &str) -> Vec<u8> {
    let b: Vec<char> = strip_names(s).chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let st = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let n: Option<u8> = b[st..i].iter().collect::<String>().parse().ok();
            if let (Some(n), Some(c)) = (n, b.get(i)) {
                if matches!(c.to_ascii_lowercase(), 'g' | 't' | 'k' | 'p' | '*') {
                    out.push(n);
                }
            }
        } else {
            i += 1;
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Parse a roster string such as "4, 5,7;10 12" into numbers (a trailing keeper mark such as "1g" is ignored here).
pub fn parse_roster(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = strip_names(s).split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// A roster string without the names: `7:Anna Müller, 12=Ben` -> `7, 12`. A name follows its number after `:` or `=`
/// and runs to the next `,` `;` or line break, so it may contain spaces (and no digits are read out of it).
fn strip_names(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_name = false;
    for c in s.chars() {
        match c {
            ',' | ';' | '\n' => {
                in_name = false;
                out.push(c);
            }
            ':' | '=' if !in_name => in_name = true,
            _ if in_name => {}
            _ => out.push(c),
        }
    }
    out
}

/// Names given in a roster string: `"7:Anna Müller, 1g=Ben, 4"` -> `[(7, "Anna Müller"), (1, "Ben")]`.
/// Entries without a name are left out; a number given twice keeps its first name.
pub fn parse_roster_names(s: &str) -> Vec<(u8, String)> {
    let mut out: Vec<(u8, String)> = Vec::new();
    for tok in s.split(|c| c == ',' || c == ';' || c == '\n') {
        let Some((num, name)) = tok.split_once(|c| c == ':' || c == '=') else { continue };
        let name = name.trim();
        let digits: String = num.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
        if let (Ok(n), false) = (digits.parse::<u8>(), name.is_empty()) {
            if !out.iter().any(|(m, _)| *m == n) {
                out.push((n, name.to_string()));
            }
        }
    }
    out
}
