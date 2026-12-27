//! Counting words and the like.

use crate::lang::say;

/// What there is of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Count {
    pub words: usize,
    pub letters: usize,
    /// Letters that aren't spaces.
    pub solid: usize,
    pub lines: usize,
    pub paragraphs: usize,
}

impl Count {
    pub fn of(text: &str) -> Self {
        let mut count = Count::default();
        let mut blank = true;
        for line in text.lines() {
            count.lines += 1;
            let empty = line.trim().is_empty();
            count.paragraphs += (blank && !empty) as usize;
            blank = empty;
            // Marks that stand alone aren't words. In Chinese and Japanese, where there are
            // no spaces between them, each letter counts as one.
            let mut within = false;
            for c in line.chars() {
                count.letters += 1;
                count.solid += !c.is_whitespace() as usize;
                let alone = matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
                    | 0xF900..=0xFAFF | 0x20000..=0x3FFFF);
                if alone {
                    count.words += 1;
                    within = false;
                } else if c.is_alphanumeric() {
                    count.words += !within as usize;
                    within = true;
                } else if c.is_whitespace() || matches!(c, '/' | '|' | '(' | ')' | '[' | ']') {
                    within = false;
                }
            }
        }
        count
    }

    /// At 230 words a minute.
    pub fn reading_time(&self) -> String {
        match (self.words as f32 / 230.).round() as usize {
            0 if self.words == 0 => say!("none").into(),
            0 => say!("under a minute").into(),
            n if n < 90 => say!("1 minute|{n} minutes", n),
            n => say!("{hours} h {minutes} min", hours = n / 60, minutes = n % 60),
        }
    }
}

/// `1,234`, with the sign that the language has for it.
pub fn number(n: usize) -> String {
    let sign = match crate::lang::now().code {
        "en" => ',',
        "de" | "es" | "nl" => '.',
        _ => '\u{A0}',
    };
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(sign);
        }
        out.push(digit);
    }
    out
}

pub fn words(n: usize) -> String {
    say!("{n} word|{n} words", n = number(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_what_people_count() {
        let count = |text| Count::of(text).words;
        assert_eq!(
            count("# It's a well-known *fact*\n\n- one\n- [ ] two\n---"),
            6
        );
        assert_eq!(count("| a | b |\n|---|---|"), 2);
        assert_eq!(count("日本語 and more"), 5);
        assert_eq!(count(" \n\n"), 0);
        assert_eq!(Count::of("a\nb\n\nc\n").paragraphs, 2);
        assert_eq!(number(1234567), "1,234,567");
    }
}
