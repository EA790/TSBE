//! Ported from `apps/media/tts.ts`.
//!
//! Everything a speech synthesiser decides before it makes a sound: number
//! reading, symbol expansion, phoneme lookup with letter-rule fallback, voice
//! selection and a per-word timed plan.

use tsbe_core::feature::Checks;

/* ------------------------------------------------------------------ numbers */

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen",
    "nineteen",
];

const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

const SCALES: [(u64, &str); 3] = [(1_000_000_000, "billion"), (1_000_000, "million"), (1_000, "thousand")];

fn under_thousand(value: u64) -> String {
    let mut parts: Vec<String> = Vec::new();
    let hundreds = value / 100;
    let rest = value % 100;
    if hundreds > 0 {
        parts.push(format!("{} hundred", ONES[hundreds as usize]));
    }
    if rest > 0 {
        if rest < 20 {
            parts.push(ONES[rest as usize].to_string());
        } else {
            let tens = (rest / 10) as usize;
            let ones = (rest % 10) as usize;
            if ones == 0 {
                parts.push(TENS[tens].to_string());
            } else {
                parts.push(format!("{}-{}", TENS[tens], ONES[ones]));
            }
        }
    }
    parts.join(" ")
}

/// An integer as spoken English. Handles the sign and the zero case.
pub fn number_to_words(value: f64) -> Result<String, String> {
    if !value.is_finite() {
        return Err("a number must be finite".to_string());
    }
    if value.fract() != 0.0 {
        // Decimals are read digit by digit after "point", as a person does.
        let mut fixed = format!("{:.10}", value);
        while fixed.ends_with('0') {
            fixed.pop();
        }
        let (whole, fraction) = fixed.split_once('.').unwrap_or((fixed.as_str(), ""));
        let head = number_to_words(whole.parse::<f64>().unwrap_or(0.0))?;
        let tail: Vec<String> = fraction
            .chars()
            .map(|digit| {
                digit
                    .to_digit(10)
                    .map(|index| ONES[index as usize].to_string())
                    .unwrap_or_else(|| digit.to_string())
            })
            .collect();
        return Ok(format!("{} point {}", head, tail.join(" ")));
    }
    if value == 0.0 {
        return Ok("zero".to_string());
    }
    let sign = if value < 0.0 { "minus " } else { "" };
    let mut remaining = value.abs() as u64;

    let mut parts: Vec<String> = Vec::new();
    for (scale, name) in SCALES {
        if remaining >= scale {
            parts.push(format!("{} {}", under_thousand(remaining / scale), name));
            remaining %= scale;
        }
    }
    if remaining > 0 {
        parts.push(under_thousand(remaining));
    }
    Ok(format!("{}{}", sign, parts.join(" ")))
}

/* -------------------------------------------------------------- expansion */

const ABBREVIATIONS: [(&str, &str); 14] = [
    ("approx.", "approximately"),
    ("dept.", "department"),
    ("mrs.", "missus"),
    ("etc.", "et cetera"),
    ("e.g.", "for example"),
    ("i.e.", "that is"),
    ("est.", "estimated"),
    ("min.", "minutes"),
    ("max.", "maximum"),
    ("mr.", "mister"),
    ("ms.", "miss"),
    ("dr.", "doctor"),
    ("st.", "saint"),
    ("vs.", "versus"),
];

fn currency_name(dollars: u64) -> &'static str {
    if dollars == 1 {
        "dollar"
    } else {
        "dollars"
    }
}

fn cent_name(cents: u64) -> &'static str {
    if cents == 1 {
        "cent"
    } else {
        "cents"
    }
}

fn chars_of(text: &str) -> Vec<char> {
    text.chars().collect()
}

fn expand_currency(text: &str) -> String {
    let chars = chars_of(text);
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '$' {
            let start = index + 1;
            let mut cursor = start;
            if cursor < chars.len() && chars[cursor] == '-' {
                cursor += 1;
            }
            let digits_start = cursor;
            while cursor < chars.len() && chars[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor > digits_start {
                let mut end = cursor;
                if end + 1 < chars.len() && chars[end] == '.' && chars[end + 1].is_ascii_digit() {
                    end += 1;
                    let mut taken = 0usize;
                    while end < chars.len() && chars[end].is_ascii_digit() && taken < 2 {
                        end += 1;
                        taken += 1;
                    }
                }
                let amount: String = chars[start..end].iter().collect();
                if let Ok(value) = amount.parse::<f64>() {
                    let sign = if value < 0.0 { "minus " } else { "" };
                    let absolute = value.abs();
                    let dollars = absolute.floor() as u64;
                    let cents = ((absolute - dollars as f64) * 100.0).round() as u64;
                    let head = format!(
                        "{}{} {}",
                        sign,
                        number_to_words(dollars as f64).unwrap_or_default(),
                        currency_name(dollars)
                    );
                    if cents > 0 {
                        out.push_str(&format!(
                            "{} {} {}",
                            head,
                            number_to_words(cents as f64).unwrap_or_default(),
                            cent_name(cents)
                        ));
                    } else {
                        out.push_str(&head);
                    }
                    index = end;
                    continue;
                }
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn expand_percent(text: &str) -> String {
    let chars = chars_of(text);
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let start = index;
        let mut cursor = start;
        if cursor < chars.len() && chars[cursor] == '-' {
            cursor += 1;
        }
        let digits_start = cursor;
        while cursor < chars.len() && chars[cursor].is_ascii_digit() {
            cursor += 1;
        }
        let mut matched = false;
        if cursor > digits_start {
            let mut end = cursor;
            if end + 1 < chars.len() && chars[end] == '.' && chars[end + 1].is_ascii_digit() {
                end += 1;
                while end < chars.len() && chars[end].is_ascii_digit() {
                    end += 1;
                }
            }
            let mut after = end;
            while after < chars.len() && chars[after].is_whitespace() {
                after += 1;
            }
            if after < chars.len() && chars[after] == '%' {
                let amount: String = chars[start..end].iter().collect();
                if let Ok(value) = amount.parse::<f64>() {
                    if let Ok(words) = number_to_words(value) {
                        out.push_str(&words);
                        out.push_str(" percent");
                        index = after + 1;
                        matched = true;
                    }
                }
            }
        }
        if matched {
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn expand_plain_numbers(text: &str) -> String {
    let chars = chars_of(text);
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let prev_ok = index == 0 || (!is_word_char(chars[index - 1]) && chars[index - 1] != '.');
        let mut cursor = index;
        if cursor < chars.len() && chars[cursor] == '-' {
            cursor += 1;
        }
        let digits_start = cursor;
        while cursor < chars.len() && chars[cursor].is_ascii_digit() {
            cursor += 1;
        }
        let mut end = cursor;
        if cursor > digits_start && end + 1 < chars.len() && chars[end] == '.' && chars[end + 1].is_ascii_digit() {
            end += 1;
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
        }
        let next_ok = end >= chars.len() || (!is_word_char(chars[end]) && chars[end] != '.');
        if prev_ok && cursor > digits_start && next_ok {
            let amount: String = chars[index..end].iter().collect();
            if let Ok(value) = amount.parse::<f64>() {
                if let Ok(words) = number_to_words(value) {
                    out.push_str(&words);
                    index = end;
                    continue;
                }
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn replace_abbreviation(text: &str, key: &str, replacement: &str) -> String {
    let chars = chars_of(text);
    let lower: Vec<char> = chars.iter().map(|ch| ch.to_ascii_lowercase()).collect();
    let pattern = chars_of(key);
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let fits = index + pattern.len() <= chars.len()
            && lower[index..index + pattern.len()] == pattern[..];
        if fits {
            let prev_ok = index == 0 || !is_word_char(chars[index - 1]);
            let after = index + pattern.len();
            let next_ok = after >= chars.len() || chars[after].is_whitespace();
            if prev_ok && next_ok {
                out.push_str(replacement);
                index = after;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn tidy_whitespace(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars = chars_of(&joined);
    let mut out = String::new();
    let punctuation = [',', '.', ';', ':', '!', '?'];
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ' '
            && index + 1 < chars.len()
            && punctuation.contains(&chars[index + 1])
        {
            index += 1;
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out.trim().to_string()
}

/// Rewrites symbols into the words a speaker says.
pub fn expand_text(text: &str) -> String {
    let mut out = expand_currency(text);
    out = expand_percent(&out);
    out = expand_plain_numbers(&out);
    for (key, replacement) in ABBREVIATIONS {
        out = replace_abbreviation(&out, key, replacement);
    }
    tidy_whitespace(&out)
}

/* --------------------------------------------------------------- phonemes */

pub const DICTIONARY: [(&str, &str); 19] = [
    ("a", "AH0"),
    ("the", "DH AH0"),
    ("hello", "HH AH0 L OW1"),
    ("world", "W ER1 L D"),
    ("shut", "SH AH1 T"),
    ("berry", "B EH1 R IY0"),
    ("engine", "EH1 N JH AH0 N"),
    ("text", "T EH1 K S T"),
    ("speech", "S P IY1 CH"),
    ("time", "T AY1 M"),
    ("is", "IH1 Z"),
    ("it", "IH1 T"),
    ("to", "T UW1"),
    ("and", "AH0 N D"),
    ("of", "AH1 V"),
    ("you", "Y UW1"),
    ("can", "K AE1 N"),
    ("read", "R IY1 D"),
    ("this", "DH IH1 S"),
];

/// Order matters: longest-first digraph table for the fallback rules.
const DIGRAPHS: [(&str, &str); 26] = [
    ("ough", "AO1"),
    ("tion", "SH AH0 N"),
    ("ch", "CH"),
    ("sh", "SH"),
    ("th", "TH"),
    ("ph", "F"),
    ("wh", "W"),
    ("ck", "K"),
    ("ng", "NG"),
    ("qu", "K W"),
    ("oo", "UW1"),
    ("ee", "IY1"),
    ("ea", "IY1"),
    ("ai", "EY1"),
    ("ay", "EY1"),
    ("oa", "OW1"),
    ("ou", "AW1"),
    ("ow", "OW1"),
    ("oi", "OY1"),
    ("oy", "OY1"),
    ("au", "AO1"),
    ("aw", "AO1"),
    ("ie", "IY1"),
    ("er", "ER0"),
    ("ar", "AA1 R"),
    ("or", "AO1 R"),
];

fn single_sound(ch: char) -> Option<&'static str> {
    Some(match ch {
        'a' => "AE1",
        'b' => "B",
        'c' => "K",
        'd' => "D",
        'e' => "EH1",
        'f' => "F",
        'g' => "G",
        'h' => "HH",
        'i' => "IH1",
        'j' => "JH",
        'k' => "K",
        'l' => "L",
        'm' => "M",
        'n' => "N",
        'o' => "AA1",
        'p' => "P",
        'q' => "K",
        'r' => "R",
        's' => "S",
        't' => "T",
        'u' => "AH1",
        'v' => "V",
        'w' => "W",
        'x' => "K S",
        'y' => "IY1",
        'z' => "Z",
        _ => return None,
    })
}

fn starts_with_at(chars: &[char], index: usize, pattern: &str) -> bool {
    let needle = chars_of(pattern);
    index + needle.len() <= chars.len() && chars[index..index + needle.len()] == needle[..]
}

fn is_vowel(ch: char) -> bool {
    matches!(ch, 'a' | 'e' | 'i' | 'o' | 'u')
}

/// Letter-rule fallback. A silent final "e" lengthens the vowel before it.
pub fn spell_to_phonemes(word: &str) -> String {
    let lower: String = word
        .to_lowercase()
        .chars()
        .filter(|ch| ch.is_ascii_lowercase() || *ch == '\'')
        .collect();
    if lower.is_empty() {
        return String::new();
    }
    if let Some((_, known)) = DICTIONARY.iter().find(|(key, _)| *key == lower) {
        return known.to_string();
    }

    let chars = chars_of(&lower);
    let length = chars.len();
    let mut phonemes: Vec<String> = Vec::new();
    let mut index = 0usize;
    let silent_e = length > 2
        && chars[length - 1] == 'e'
        && !(is_vowel(chars[length - 3]) && chars[length - 2] == 'e');

    while index < length {
        if silent_e && index == length - 1 {
            break;
        }
        let mut matched = false;
        for (letters, sound) in DIGRAPHS {
            if starts_with_at(&chars, index, letters) {
                let width = chars_of(letters).len();
                // A digraph that would swallow the silent e is really two sounds.
                if silent_e && index + width >= length - 1 && letters != "ng" {
                    continue;
                }
                phonemes.push(sound.to_string());
                index += width;
                matched = true;
                break;
            }
        }
        if matched {
            continue;
        }
        if let Some(sound) = single_sound(chars[index]) {
            phonemes.push(sound.to_string());
        }
        index += 1;
    }
    // A silent e still marks a long vowel; promote the last vowel's stress digit.
    if silent_e {
        for slot in phonemes.iter_mut().rev() {
            if slot.starts_with(|ch: char| matches!(ch, 'A' | 'E' | 'I' | 'O' | 'U')) {
                let first = slot.chars().next().unwrap_or('A');
                let rest: String = slot.chars().skip(1).filter(|ch| !ch.is_ascii_digit()).collect();
                *slot = format!("{}{}1", first, rest);
                break;
            }
        }
    }
    phonemes.join(" ")
}

/// Phoneme count, ignoring stress digits.
pub fn phoneme_count(phonemes: &str) -> usize {
    phonemes.split_whitespace().filter(|token| !token.is_empty()).count()
}

/* ----------------------------------------------------------------- voices */

#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub id: &'static str,
    /// BCP-47 language tag.
    pub lang: &'static str,
    pub name: &'static str,
    /// Multiplier on the nominal rate; 1 is normal.
    pub rate: Option<f64>,
    /// Semitones.
    pub pitch: Option<f64>,
}

pub const VOICES: [Voice; 4] = [
    Voice { id: "en-gb-f", lang: "en-GB", name: "Ada", rate: Some(1.0), pitch: None },
    Voice { id: "en-us-m", lang: "en-US", name: "Marcus", rate: Some(1.05), pitch: None },
    Voice { id: "en-us-f", lang: "en-US", name: "Nora", rate: Some(0.95), pitch: None },
    Voice { id: "fr-fr-f", lang: "fr-FR", name: "Camille", rate: None, pitch: None },
];

/// Picks the best voice for a language; unsupported languages report `None`.
pub fn choose_voice(lang: Option<&str>, voices: &[Voice]) -> Option<Voice> {
    if voices.is_empty() {
        return None;
    }
    let lang = match lang {
        Some(lang) => lang,
        None => return voices.first().cloned(),
    };
    let wanted = lang.to_lowercase();
    let base = wanted.split('-').next().unwrap_or("");
    if let Some(exact) = voices.iter().find(|voice| voice.lang.to_lowercase() == wanted) {
        return Some(exact.clone());
    }
    let same_base: Vec<&Voice> = voices
        .iter()
        .filter(|voice| voice.lang.to_lowercase().split('-').next().unwrap_or("") == base)
        .collect();
    if same_base.is_empty() {
        return None;
    }
    if let Some(exact_base) = same_base.iter().find(|voice| voice.lang.to_lowercase() == base) {
        return Some((*exact_base).clone());
    }
    Some(same_base[0].clone())
}

/* -------------------------------------------------------------------- plan */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentKind {
    Word,
    Pause,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub kind: SegmentKind,
    pub text: String,
    pub phonemes: String,
    pub start_ms: f64,
    pub duration_ms: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Utterance {
    pub segments: Vec<Segment>,
    pub words: Vec<String>,
    /// Total including trailing pauses.
    pub duration_ms: f64,
    pub voice: Voice,
}

#[derive(Clone, Debug, Default)]
pub struct SpeakOptions {
    pub wpm: Option<f64>,
    pub voice: Option<Voice>,
    /// Append a pause at the end, in milliseconds.
    pub trailing_pause_ms: Option<f64>,
}

fn pause_after(punctuation: &str) -> Option<f64> {
    match punctuation.chars().last() {
        Some('.') | Some('!') | Some('?') => Some(350.0),
        Some(':') | Some(';') => Some(250.0),
        Some(',') => Some(180.0),
        _ => None,
    }
}

/// Reference phoneme count per word at the nominal rate.
const REFERENCE_PHONEMES: f64 = 4.0;

#[derive(Clone, Debug, PartialEq)]
struct Token {
    word: String,
    punctuation: String,
}

/// Splits text into words and the punctuation that follows each one.
fn tokenise(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    for raw in text.split_whitespace() {
        if raw.is_empty() {
            continue;
        }
        let chars = chars_of(raw);
        let mut split = chars.len();
        while split > 0 && matches!(chars[split - 1], '.' | ',' | ';' | ':' | '!' | '?') {
            split -= 1;
        }
        let punctuation: String = chars[split..].iter().collect();
        let body: Vec<char> = chars[..split].to_vec();
        let start = body
            .iter()
            .position(|ch| ch.is_ascii_alphanumeric() || *ch == '\'')
            .unwrap_or(body.len());
        let end = body
            .iter()
            .rposition(|ch| ch.is_ascii_alphanumeric() || *ch == '\'')
            .map(|at| at + 1)
            .unwrap_or(start);
        let word: String = if start < end {
            body[start..end].iter().collect()
        } else {
            String::new()
        };
        if !word.is_empty() {
            tokens.push(Token { word, punctuation });
        }
    }
    tokens
}

/// Explicit `<break time="500ms"/>` durations, in milliseconds, in order.
pub fn breaks_in(text: &str) -> Vec<f64> {
    let chars = chars_of(text);
    let lower: Vec<char> = chars.iter().map(|ch| ch.to_ascii_lowercase()).collect();
    let mut out = Vec::new();
    let mut index = 0usize;
    let keyword = ['<', 'b', 'r', 'e', 'a', 'k'];
    while index + keyword.len() <= chars.len() {
        if lower[index..index + keyword.len()] != keyword {
            index += 1;
            continue;
        }
        let mut cursor = index + keyword.len();
        while cursor < chars.len() && chars[cursor].is_whitespace() {
            cursor += 1;
        }
        let time = ['t', 'i', 'm', 'e', '='];
        if cursor + time.len() > chars.len() || lower[cursor..cursor + time.len()] != time {
            index += 1;
            continue;
        }
        cursor += time.len();
        if cursor >= chars.len() || chars[cursor] != '"' {
            index += 1;
            continue;
        }
        cursor += 1;
        let number_start = cursor;
        while cursor < chars.len() && (chars[cursor].is_ascii_digit() || chars[cursor] == '.') {
            cursor += 1;
        }
        if cursor == number_start {
            index += 1;
            continue;
        }
        let number: String = chars[number_start..cursor].iter().collect();
        let unit_start = cursor;
        while cursor < chars.len() && chars[cursor].is_ascii_alphabetic() {
            cursor += 1;
        }
        let unit: String = lower[unit_start..cursor].iter().collect();
        if unit != "ms" && unit != "s" {
            index += 1;
            continue;
        }
        if cursor >= chars.len() || chars[cursor] != '"' {
            index += 1;
            continue;
        }
        cursor += 1;
        while cursor < chars.len() && chars[cursor].is_whitespace() {
            cursor += 1;
        }
        if cursor < chars.len() && chars[cursor] == '/' {
            cursor += 1;
        }
        while cursor < chars.len() && chars[cursor].is_whitespace() {
            cursor += 1;
        }
        if cursor >= chars.len() || chars[cursor] != '>' {
            index += 1;
            continue;
        }
        if let Ok(value) = number.parse::<f64>() {
            out.push(if unit == "s" { (value * 1000.0).round() } else { value.round() });
            index = cursor + 1;
            continue;
        }
        index = cursor + 1;
    }
    out
}

fn strip_tags(text: &str) -> String {
    let chars = chars_of(text);
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '<' {
            if let Some(offset) = chars[index..].iter().position(|ch| *ch == '>') {
                out.push(' ');
                index += offset + 1;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// Builds the timed plan for an utterance.
pub fn plan_utterance(text: &str, options: SpeakOptions) -> Result<Utterance, String> {
    let wpm = options.wpm.unwrap_or(180.0);
    if !(wpm > 0.0) {
        return Err("words per minute must be positive".to_string());
    }
    let voice = options.voice.clone().unwrap_or_else(|| VOICES[0].clone());
    let rate = voice.rate.unwrap_or(1.0);
    if !(rate > 0.0) {
        return Err("voice rate must be positive".to_string());
    }

    let words_per_ms = wpm * rate / 60_000.0;
    let expanded = expand_text(&strip_tags(text));
    let tokens = tokenise(&expanded);
    let mut segments: Vec<Segment> = Vec::new();
    let mut cursor = 0.0f64;

    let mut push_break = |segments: &mut Vec<Segment>, cursor: &mut f64, ms: f64| {
        if ms <= 0.0 {
            return;
        }
        segments.push(Segment {
            kind: SegmentKind::Pause,
            text: String::new(),
            phonemes: String::new(),
            start_ms: *cursor,
            duration_ms: ms,
        });
        *cursor += ms;
    };

    for (index, token) in tokens.iter().enumerate() {
        let phonemes = spell_to_phonemes(&token.word);
        let count = phoneme_count(&phonemes).max(1) as f64;
        let duration = ((1.0 / words_per_ms) * (count / REFERENCE_PHONEMES)).round();
        segments.push(Segment {
            kind: SegmentKind::Word,
            text: token.word.clone(),
            phonemes,
            start_ms: cursor,
            duration_ms: duration,
        });
        cursor += duration;
        if let Some(pause) = pause_after(&token.punctuation) {
            if index < tokens.len() - 1 {
                push_break(&mut segments, &mut cursor, pause);
            }
        }
    }

    // Explicit breaks are appended after the spoken text, which is how a host queues them.
    for ms in breaks_in(text) {
        push_break(&mut segments, &mut cursor, ms);
    }
    push_break(&mut segments, &mut cursor, options.trailing_pause_ms.unwrap_or(0.0));

    Ok(Utterance {
        words: tokens.iter().map(|token| token.word.clone()).collect(),
        segments,
        duration_ms: cursor,
        voice,
    })
}

/// Convenience: how long the text takes at a rate, without building segments.
pub fn estimate_duration_ms(text: &str, options: SpeakOptions) -> Result<f64, String> {
    Ok(plan_utterance(text, options)?.duration_ms)
}

/// The word active at a playhead position, for highlighting.
pub fn word_at(utterance: &Utterance, position_ms: f64) -> Option<Segment> {
    for segment in &utterance.segments {
        if position_ms >= segment.start_ms && position_ms < segment.start_ms + segment.duration_ms {
            return if segment.kind == SegmentKind::Word {
                Some(segment.clone())
            } else {
                None
            };
        }
    }
    None
}

fn ok(value: bool) -> &'static str {
    if value { "ok" } else { "miss" }
}

pub struct TtsApp;

impl crate::AppFeature for TtsApp {
    fn id(&self) -> u32 { 22 }
    fn key(&self) -> &'static str { "tts" }
    fn name(&self) -> &'static str { "Text to Speech" }
    fn group(&self) -> &'static str { "media" }
    fn api(&self) -> &'static [&'static str] {
        &["numberToWords", "expandText", "spellToPhonemes", "chooseVoice", "planUtterance", "wordAt"]
    }
    fn requires(&self) -> &'static [&'static str] { &["media"] }
    fn simulated(&self) -> bool { true }
    fn note(&self) -> &'static str {
        "Text analysis, phonemes and timing are real; the host renders audio."
    }
    fn run(&self, c: &mut Checks) {
        // Number reading.
        c.eq_str("zero is spoken", &number_to_words(0.0).unwrap_or_default(), "zero");
        c.eq_str("a digit is a word", &number_to_words(7.0).unwrap_or_default(), "seven");
        c.eq_str("teens are one word", &number_to_words(13.0).unwrap_or_default(), "thirteen");
        c.eq_str("tens and units are hyphenated", &number_to_words(21.0).unwrap_or_default(), "twenty-one");
        c.eq_str("a round ten has no unit", &number_to_words(40.0).unwrap_or_default(), "forty");
        c.eq_str("a hundred is spoken plainly", &number_to_words(100.0).unwrap_or_default(), "one hundred");
        c.eq_str("and with a unit", &number_to_words(101.0).unwrap_or_default(), "one hundred one");
        c.eq_str("a thousand is scaled", &number_to_words(1000.0).unwrap_or_default(), "one thousand");
        c.eq_str(
            "scales and hundreds combine",
            &number_to_words(1234.0).unwrap_or_default(),
            "one thousand two hundred thirty-four",
        );
        c.eq_str("a negative number is signed", &number_to_words(-5.0).unwrap_or_default(), "minus five");
        c.eq_str(
            "decimals are read digit by digit",
            &number_to_words(3.5).unwrap_or_default(),
            "three point five",
        );
        c.eq_str("a non-finite number is refused", if number_to_words(f64::NAN).is_err() { "err" } else { "ok" }, "err");

        // Expansion.
        c.eq_str("currency becomes dollars and cents", &expand_text("$12.50"), "twelve dollars fifty cents");
        c.eq_str("a single dollar is singular", &expand_text("$1"), "one dollar");
        c.eq_str("a single cent is singular", &expand_text("$1.01"), "one dollar one cent");
        c.eq_str("a percentage is spoken", &expand_text("50%"), "fifty percent");
        c.eq_str("an abbreviation is expanded", &expand_text("Dr. Smith"), "doctor Smith");
        c.eq_str("a multi-part abbreviation wins", &expand_text("e.g. apples"), "for example apples");
        c.eq_str("a bare number in prose is expanded", &expand_text("in 3 days"), "in three days");
        c.eq_str("whitespace is normalised", &expand_text("    spaced   out   "), "spaced out");

        // Phonemes.
        c.eq_str("a known word uses its dictionary entry", &spell_to_phonemes("hello"), "HH AH0 L OW1");
        c.ok(
            "the dictionary pronunciation has five phonemes",
            phoneme_count(&spell_to_phonemes("engine")) == 5,
        );
        let novel = spell_to_phonemes("zorbax");
        c.ok("an unknown word still gets a pronunciation", !novel.is_empty());
        c.eq_str("and it is deterministic", &spell_to_phonemes("zorbax"), &novel);
        c.ok("a digraph at the start is one sound", spell_to_phonemes("shut").starts_with("SH"));
        c.ok(
            "a digraph is not read letter by letter",
            phoneme_count(&spell_to_phonemes("through")) <= 4,
        );
        c.eq_str("an empty word has no phonemes", &spell_to_phonemes(""), "");

        // Voice selection.
        c.eq_str(
            "an exact tag is matched",
            choose_voice(Some("en-US"), &VOICES).map(|v| v.lang).unwrap_or(""),
            "en-US",
        );
        c.eq_str(
            "a missing region falls back to the base language",
            &choose_voice(Some("en-AU"), &VOICES)
                .map(|v| v.lang.split('-').next().unwrap_or("").to_string())
                .unwrap_or_default(),
            "en",
        );
        c.eq_str(
            "a base language with a registered voice is used",
            choose_voice(Some("fr-CA"), &VOICES).map(|v| v.lang).unwrap_or(""),
            "fr-FR",
        );
        c.ok(
            "an unsupported language is reported, not faked",
            choose_voice(Some("ja-JP"), &VOICES).is_none(),
        );
        c.eq_str(
            "no preference gets the default voice",
            choose_voice(None, &VOICES).map(|v| v.id).unwrap_or(""),
            VOICES[0].id,
        );

        // Plan timing.
        let plan = plan_utterance(
            "Hello world. This is text.",
            SpeakOptions {
                wpm: Some(300.0),
                voice: Some(VOICES[0].clone()),
                trailing_pause_ms: None,
            },
        )
        .expect("valid plan");
        c.eq_usize("every word is in the plan", plan.words.len(), 5);
        let word_segments: Vec<&Segment> = plan
            .segments
            .iter()
            .filter(|segment| segment.kind == SegmentKind::Word)
            .collect();
        c.eq_usize("and has a word segment", word_segments.len(), 5);
        c.ok(
            "a full stop inserts a pause",
            plan.segments.iter().any(|segment| segment.kind == SegmentKind::Pause),
        );
        for pair in word_segments.windows(2) {
            c.ok(
                "word offsets never overlap",
                pair[1].start_ms >= pair[0].start_ms + pair[0].duration_ms,
            );
        }
        c.close("the first word starts at zero", word_segments[0].start_ms, 0.0, 1e-9);
        let last = word_segments[word_segments.len() - 1];
        c.ok(
            "the total covers the last word",
            plan.duration_ms >= last.start_ms + last.duration_ms,
        );

        // Longer words take longer; a faster rate takes less time.
        let short = plan_utterance("cat", SpeakOptions { wpm: Some(200.0), ..Default::default() })
            .expect("valid plan")
            .segments[0]
            .clone();
        let long = plan_utterance("engineering", SpeakOptions { wpm: Some(200.0), ..Default::default() })
            .expect("valid plan")
            .segments[0]
            .clone();
        c.ok("a longer word takes longer to say", long.duration_ms > short.duration_ms);
        c.ok(
            "a faster rate is shorter",
            estimate_duration_ms("hello there", SpeakOptions { wpm: Some(300.0), ..Default::default() })
                .unwrap_or(0.0)
                < estimate_duration_ms("hello there", SpeakOptions { wpm: Some(150.0), ..Default::default() })
                    .unwrap_or(0.0),
        );
        c.close(
            "four phonemes at 300 wpm is a fifth of a second",
            plan_utterance("hello", SpeakOptions { wpm: Some(300.0), ..Default::default() })
                .map(|p| p.duration_ms)
                .unwrap_or(0.0),
            200.0,
            1e-9,
        );
        let mut doubled = VOICES[0].clone();
        doubled.rate = Some(2.0);
        c.close(
            "a doubled voice rate halves it",
            plan_utterance("hello", SpeakOptions { wpm: Some(300.0), voice: Some(doubled), ..Default::default() })
                .map(|p| p.duration_ms)
                .unwrap_or(0.0),
            100.0,
            1e-9,
        );

        // Punctuation pauses are the durations the table promises.
        let comma = plan_utterance("one, two", SpeakOptions::default()).expect("valid plan");
        c.close(
            "a comma pauses 180 ms",
            comma
                .segments
                .iter()
                .find(|segment| segment.kind == SegmentKind::Pause)
                .map(|segment| segment.duration_ms)
                .unwrap_or(0.0),
            180.0,
            1e-9,
        );
        let period = plan_utterance("one. two", SpeakOptions::default())
            .expect("valid plan")
            .segments
            .into_iter()
            .find(|segment| segment.kind == SegmentKind::Pause)
            .unwrap_or(Segment {
                kind: SegmentKind::Pause,
                text: String::new(),
                phonemes: String::new(),
                start_ms: 0.0,
                duration_ms: 0.0,
            });
        c.close("a full stop pauses 350 ms", period.duration_ms, 350.0, 1e-9);

        // Numbers are expanded inside the plan, not spoken as digits.
        let priced = plan_utterance("$5 please", SpeakOptions::default()).expect("valid plan");
        c.ok("currency is expanded before speaking", priced.words.iter().any(|w| w == "five"));
        c.ok("including its unit", priced.words.iter().any(|w| w == "dollars"));

        // Explicit breaks and the trailing pause.
        let with_break = plan_utterance("hello <break time=\"500ms\"/> world", SpeakOptions::default())
            .expect("valid plan");
        c.ok(
            "a break tag becomes a pause",
            with_break
                .segments
                .iter()
                .any(|segment| segment.kind == SegmentKind::Pause && segment.duration_ms == 500.0),
        );
        let trailing = plan_utterance("hi", SpeakOptions { trailing_pause_ms: Some(120.0), ..Default::default() })
            .expect("valid plan")
            .duration_ms
            - estimate_duration_ms("hi", SpeakOptions::default()).unwrap_or(0.0);
        c.close("a trailing pause is added", trailing, 120.0, 1e-9);
        c.eq_str(
            "a zero rate is rejected",
            if plan_utterance("hi", SpeakOptions { wpm: Some(0.0), ..Default::default() }).is_err() {
                "err"
            } else {
                "ok"
            },
            "err",
        );

        // Playhead lookup.
        c.eq_str(
            "the word at zero is the first word",
            &word_at(&plan, 0.0).map(|segment| segment.text).unwrap_or_default(),
            "Hello",
        );
        c.ok("past the end there is no word", word_at(&plan, plan.duration_ms + 10.0).is_none());
        c.close(
            "a word is current from its start",
            word_at(&plan, word_segments[1].start_ms)
                .map(|segment| segment.start_ms)
                .unwrap_or(-1.0),
            word_segments[1].start_ms,
            1e-9,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::TtsApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
