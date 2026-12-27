//! From Org, which Emacs keeps its notes and plans in.

use std::collections::HashMap;

use super::light::*;
use super::{Block, Doc, Item, Run, Style, What};
use crate::md::{Align, entities};

#[derive(Default)]
struct Reader {
    notes: Notes,
    /// Headings are a level further down under a title.
    below: usize,
    /// What the next block is called.
    caption: Option<String>,
}

pub fn read(text: &str) -> Doc {
    let text = text.replace("\r\n", "\n");
    let mut reader = Reader::default();
    let mut doc = Doc::default();
    let mut lines: Vec<&str> = Vec::new();
    let mut places = HashMap::new();
    let mut note: Option<String> = None;
    let mut title = String::new();
    let mut inside = false;
    for line in text.split('\n') {
        let small = line.trim_start().to_lowercase();
        inside = match inside {
            true => !small.starts_with("#+end_"),
            false => small.starts_with("#+begin_"),
        };
        // Notes are apart from where they are used, and end where something else begins.
        if let Some((name, words)) = definition(line).filter(|_| !inside) {
            reader.notes.texts.insert(name.to_owned(), words.to_owned());
            note = Some(name.to_owned());
            continue;
        }
        if let Some(name) = &note {
            let double = is_blank(line) && reader.notes.texts[name].ends_with("\n");
            if !line.starts_with('*') && !double {
                let text = reader.notes.texts.entry(name.clone()).or_default();
                text.push('\n');
                text.push_str(line);
                continue;
            }
            note = None;
        }
        if let Some((key, value)) = keyword(line).filter(|_| !inside) {
            let value = value.trim().to_owned();
            let name = match key.as_str() {
                "title" => {
                    let gap = if title.is_empty() { "" } else { " " };
                    title += &format!("{gap}{value}");
                    continue;
                }
                "author" | "date" | "description" => key.as_str(),
                "language" => "lang",
                "filetags" | "keywords" => "tags",
                _ => "",
            };
            if !name.is_empty() {
                let value = match name {
                    "tags" => {
                        let apart = |c: char| c.is_whitespace() || matches!(c, ':' | ',');
                        let tags = value.split(apart).filter(|t| !t.is_empty());
                        tags.collect::<Vec<_>>().join(", ")
                    }
                    _ => value.trim_matches(['<', '>', '[', ']']).to_owned(),
                };
                if !value.is_empty() {
                    doc.fields.push((name.to_owned(), value));
                }
                continue;
            }
        }
        lines.push(line);
    }
    // A place that has a name of its own is most often a heading's.
    let mut last = String::new();
    for line in &lines {
        if let Some((_, words)) = starred(line) {
            let (words, tags) = parted(words);
            last = words + &tags;
        } else if let Some(id) = line.trim().strip_prefix(":CUSTOM_ID:") {
            places.insert(id.trim().to_lowercase(), last.clone());
        }
    }
    reader.below = !title.is_empty() as usize;
    if !title.is_empty() {
        doc.blocks.push(heading(1, reader.inline(&title)));
        doc.title = title;
    }
    doc.blocks.extend(reader.blocks(&lines));
    doc.notes = reader.notes.all;
    relink(&mut doc, &places);
    doc
}

/// `[fn:name] words`, at the start of a line.
fn definition(line: &str) -> Option<(&str, &str)> {
    let (name, words) = line.strip_prefix("[fn:")?.split_once(']')?;
    (!name.is_empty() && !name.contains([':', ' '])).then_some((name, words.trim_start()))
}

/// `#+KEY: value`, with the key in small letters.
fn keyword(line: &str) -> Option<(String, &str)> {
    let (key, value) = line.trim_start().strip_prefix("#+")?.split_once(':')?;
    let key = key.split('[').next().unwrap_or(key);
    (!key.contains(' ')).then(|| (key.to_lowercase(), value))
}

fn starred(line: &str) -> Option<(usize, &str)> {
    let words = line.trim_start_matches('*');
    let level = line.len() - words.len();
    (level > 0 && words.starts_with(' ')).then(|| (level, words.trim()))
}

/// The words of a heading without how much it matters, `[#A]`, and its tags.
fn parted(words: &str) -> (String, String) {
    let mut words = words.to_owned();
    if let Some(at) = words.find("[#")
        && words.get(at + 3..at + 4) == Some("]")
    {
        let after = words[at + 4..].trim_start().to_owned();
        words.replace_range(at.., &after);
    }
    let mut tags = String::new();
    if let Some((before, last)) = words.rsplit_once(' ')
        && last.len() > 2
        && last.starts_with(':')
        && last.ends_with(':')
    {
        let all = last.split(':').filter(|t| !t.is_empty());
        tags = all.map(|t| format!(" #{t}")).collect();
        words = before.trim().to_owned();
    }
    (words, tags)
}

/// The sign of an item, its number if it has one, and where its words begin.
fn bullet(line: &str) -> Option<(Option<u64>, usize)> {
    let lead = indent(line);
    let words = &line[lead..];
    let sign = words.split(' ').next().unwrap_or("");
    let number = sign.strip_suffix(['.', ')']);
    let number = match number {
        Some(n) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => Some(n.parse().ok()?),
        // A star at the start of a line is a heading.
        _ if sign == "-" || sign == "+" || sign == "*" && lead > 0 => None,
        _ => return None,
    };
    Some((number, lead + sign.len()))
}

impl Reader {
    fn blocks(&mut self, lines: &[&str]) -> Vec<Block> {
        let mut out = Vec::new();
        let mut text: Vec<&str> = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let found = match is_blank(line) {
                true => Some((Vec::new(), i + 1)),
                false => self.special(lines, i),
            };
            let Some((blocks, next)) = found else {
                text.push(line.trim());
                i += 1;
                continue;
            };
            self.end(&mut text, &mut out);
            out.extend(blocks);
            i = next.max(i + 1);
        }
        self.end(&mut text, &mut out);
        out
    }

    /// Ends the paragraph.
    fn end(&mut self, text: &mut Vec<&str>, out: &mut Vec<Block>) {
        let words = std::mem::take(text).join("\n");
        if words.is_empty() {
            return;
        }
        let mut block = paragraph(self.inline(&words));
        if let (Some(Block::Paragraph(runs)), Some(said)) = (&mut block, self.caption.take()) {
            match &mut runs[..] {
                [
                    Run {
                        what: What::Picture(picture),
                        ..
                    },
                ] => {
                    picture.alt = super::words(&self.inline(&said));
                }
                _ => out.extend(self.titled(&said)),
            }
        }
        out.extend(block);
    }

    fn titled(&mut self, said: &str) -> Option<Block> {
        let mut runs = self.inline(said);
        runs.iter_mut().for_each(|r| r.style.italic = true);
        paragraph(runs)
    }

    fn special(&mut self, lines: &[&str], i: usize) -> Option<(Vec<Block>, usize)> {
        let line = lines[i];
        let whole = line.trim();
        if let Some((level, words)) = starred(line) {
            return Some((vec![self.heading(level, words)], i + 1));
        }
        let small = whole.to_lowercase();
        if let Some(named) = small.strip_prefix("#+begin_") {
            let name = named.split_whitespace().next().unwrap_or("").to_owned();
            let close = format!("#+end_{name}");
            let ends = |l: &&str| l.trim().eq_ignore_ascii_case(&close);
            let end = i + 1 + lines[i + 1..].iter().position(ends)?;
            let said = whole["#+begin_".len() + name.len()..].trim();
            let blocks = self.block(&name, said, &lines[i + 1..end]);
            return Some((blocks, end + 1));
        }
        if let Some((key, value)) = keyword(line) {
            if key == "caption" {
                self.caption = Some(value.trim().to_owned());
            }
            return Some((Vec::new(), i + 1));
        }
        if whole == "#" || whole.starts_with("# ") {
            return Some((Vec::new(), i + 1));
        }
        // A drawer: what Emacs notes down for itself.
        if whole.starts_with(':') && whole.ends_with(':') && whole.len() > 2 && !whole.contains(' ')
        {
            let ends = |l: &&str| l.trim().eq_ignore_ascii_case(":end:");
            if let Some(end) = lines[i + 1..].iter().position(ends) {
                return Some((Vec::new(), i + end + 2));
            }
        }
        if whole.starts_with("CLOSED:") {
            return Some((Vec::new(), i + 1));
        }
        let same = |is: &dyn Fn(&str) -> bool| {
            let more = lines[i..].iter().take_while(|l| is(l.trim()));
            i + more.count()
        };
        if whole == ":" || whole.starts_with(": ") {
            let end = same(&|l| l == ":" || l.starts_with(": "));
            let lines: Vec<&str> = lines[i..end]
                .iter()
                .map(|l| l.trim_start().get(2..).unwrap_or(""))
                .collect();
            return Some((vec![code("", &lines)], end));
        }
        if whole.len() >= 5 && whole.bytes().all(|b| b == b'-') {
            return Some((vec![Block::Rule], i + 1));
        }
        if whole.starts_with('|') {
            let end = same(&|l| l.starts_with('|'));
            let mut out = Vec::new();
            if let Some(said) = self.caption.take() {
                out.extend(self.titled(&said));
            }
            out.extend(self.table(&lines[i..end]));
            return Some((out, end));
        }
        bullet(line)?;
        Some(self.list(lines, i))
    }

    fn heading(&mut self, level: usize, words: &str) -> Block {
        let (words, tags) = parted(words);
        let mut runs = self.inline(&words);
        runs.push(Run::text(tags));
        heading(level + self.below, runs)
    }

    fn block(&mut self, name: &str, said: &str, lines: &[&str]) -> Vec<Block> {
        let mut out = Vec::new();
        if let Some(said) = self.caption.take() {
            out.extend(self.titled(&said));
        }
        let first = said.split_whitespace().next().unwrap_or("");
        match name {
            "src" | "example" => {
                // A comma keeps a line from being Org.
                let bare = |l: &&str| {
                    let lead = indent(l);
                    let rest = &l[lead..];
                    let kept = rest.starts_with(",*") || rest.starts_with(",#+");
                    match kept {
                        true => format!("{}{}", &l[..lead], &rest[1..]),
                        false => l.to_string(),
                    }
                };
                let lines: Vec<String> = lines.iter().map(bare).collect();
                let lines: Vec<&str> = lines.iter().map(|l| &**l).collect();
                let language = if name == "src" { first } else { "" };
                out.push(code(language, &lines));
            }
            "export" => out.push(code(first, lines)),
            "comment" => {}
            "quote" => out.push(Block::Quote(self.blocks(&dedent(lines)))),
            "center" => out.push(Block::Middle(self.blocks(&dedent(lines)))),
            "verse" => {
                let mut runs = Vec::new();
                for line in dedent(lines) {
                    runs.extend(self.inline(line));
                    runs.push(broken(Style::default()));
                }
                out.extend(paragraph(runs).map(|p| Block::Quote(vec![p])));
            }
            _ => {
                let inside = self.blocks(&dedent(lines));
                match callout(name) {
                    Some(kind) => out.push(called(kind, None, inside)),
                    None => out.extend(inside),
                }
            }
        }
        out
    }

    fn table(&mut self, lines: &[&str]) -> Option<Block> {
        let mut rows = Vec::new();
        let mut aligns = Vec::new();
        let mut header = false;
        for line in lines {
            let line = line.trim();
            if line.starts_with("|-") {
                header |= rows.len() == 1;
                continue;
            }
            let inside = line[1..].strip_suffix('|').unwrap_or(&line[1..]);
            let cells: Vec<&str> = inside.split('|').map(str::trim).collect();
            // `<r>` in a column says where its words stand.
            let side = |c: &&str| {
                let c = c
                    .trim_matches(['<', '>'])
                    .trim_end_matches(|c: char| c.is_ascii_digit());
                match c {
                    "r" => Some(Align::Right),
                    "c" => Some(Align::Center),
                    "l" => Some(Align::Left),
                    _ => None,
                }
            };
            let sides = |c: &&str| c.is_empty() || c.starts_with('<') && c.ends_with('>');
            if cells.iter().all(sides) && cells.iter().any(|c| !c.is_empty()) {
                aligns = cells
                    .iter()
                    .map(|c| side(c).unwrap_or(Align::None))
                    .collect();
                continue;
            }
            let row = cells.into_iter().map(|c| super::trimmed(self.inline(c)));
            rows.push(row.collect());
        }
        table(rows, aligns, header)
    }

    fn list(&mut self, lines: &[&str], from: usize) -> (Vec<Block>, usize) {
        let deep = indent(lines[from]);
        let mut items = Vec::new();
        let mut start = None;
        let mut i = from;
        let ordered = bullet(lines[from]).is_some_and(|b| b.0.is_some());
        while i < lines.len() && indent(lines[i]) == deep {
            let Some((number, at)) = bullet(lines[i]).filter(|b| b.0.is_some() == ordered) else {
                break;
            };
            let mut words = lines[i].get(at..).unwrap_or("").trim();
            let mut number = number;
            if let Some((n, rest)) = words.strip_prefix("[@").and_then(|w| w.split_once(']')) {
                (number, words) = (n.parse().ok(), rest.trim_start());
            }
            start = start.or(number);
            let boxes = [("[ ]", false), ("[X]", true), ("[x]", true), ("[-]", false)];
            let task = boxes.iter().find(|(sign, _)| words.starts_with(sign));
            if task.is_some() {
                words = words[3..].trim_start();
            }
            // Two empty lines end every list.
            let mut end = under(lines, i + 1, deep);
            if let Some(gap) = lines[i + 1..end]
                .windows(2)
                .position(|w| w.iter().all(|l| is_blank(l)))
            {
                end = i + 1 + gap;
            }
            let more = dedent(&lines[i + 1..end]);
            let item = match words
                .split_once(" :: ")
                .or(words.strip_suffix(" ::").map(|w| (w, "")))
            {
                Some((name, means)) if !ordered => {
                    let name = self.inline(name);
                    let inside = [&[means][..], &more].concat();
                    term(name, self.blocks(&inside))
                }
                _ => Item {
                    task: None,
                    blocks: self.blocks(&[&[words][..], &more].concat()),
                },
            };
            items.push(Item {
                task: task.map(|t| t.1),
                ..item
            });
            i = end;
            // The next one can come after an empty line.
            let next = (i..lines.len()).find(|n| !is_blank(lines[*n]));
            match next {
                Some(next) if next - i < 2 => i = next,
                _ => break,
            }
        }
        (vec![list(ordered.then(|| start.unwrap_or(1)), items)], i)
    }

    // ---- in a line

    fn inline(&mut self, text: &str) -> Vec<Run> {
        self.line(text, Style::default())
    }

    fn line(&mut self, text: &str, style: Style) -> Vec<Run> {
        let mut out = Vec::new();
        let mut said = String::new();
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            if let Some((len, runs)) = self.mark(rest, text[..at].chars().last(), style) {
                out.push(Run::styled(std::mem::take(&mut said), style));
                out.extend(runs);
                at += len;
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ');
            said.push(if c == '\n' { ' ' } else { c });
            at += c.len_utf8();
        }
        out.push(Run::styled(said, style));
        out
    }

    fn mark(&mut self, rest: &str, last: Option<char>, style: Style) -> Option<(usize, Vec<Run>)> {
        let first = rest.chars().next()?;
        match first {
            '*' | '/' | '_' | '+' => {
                if first == '_' && last.is_some_and(char::is_alphanumeric) {
                    let (inside, len) = braced(&rest[1..])?;
                    let sub = Style { sub: true, ..style };
                    return Some((len + 1, self.line(inside, sub)));
                }
                let (inside, len) = around(rest, &rest[..1], last)?;
                let look = match first {
                    '*' => Style {
                        bold: true,
                        ..style
                    },
                    '/' => Style {
                        italic: true,
                        ..style
                    },
                    '_' => Style {
                        under: true,
                        ..style
                    },
                    _ => Style {
                        strike: true,
                        ..style
                    },
                };
                Some((len, self.line(inside, look)))
            }
            '=' | '~' => {
                let (inside, len) = around(rest, &rest[..1], last)?;
                let look = Style {
                    code: true,
                    ..style
                };
                Some((len, vec![Run::styled(inside.replace('\n', " "), look)]))
            }
            '^' if last.is_some_and(|c| !c.is_whitespace()) => {
                let (inside, len) = braced(&rest[1..])?;
                let sup = Style { sup: true, ..style };
                Some((len + 1, self.line(inside, sup)))
            }
            '\\' => {
                if let Some(after) = rest.strip_prefix("\\\\")
                    && (after.trim_start_matches(' ').is_empty()
                        || after.trim_start_matches(' ').starts_with('\n'))
                {
                    let len = rest.find('\n').map_or(rest.len(), |n| n + 1);
                    return Some((len, vec![broken(style)]));
                }
                if rest.starts_with("\\(") {
                    let end = rest.find("\\)")?;
                    let look = Style {
                        code: true,
                        ..style
                    };
                    return Some((end + 2, vec![Run::styled(&rest[2..end], look)]));
                }
                // `\alpha`, by the names that HTML has too.
                let name = &rest[1..];
                let end = name
                    .find(|c: char| !c.is_ascii_alphabetic())
                    .unwrap_or(name.len());
                let entity = format!("&{};", &name[..end]);
                let letter = entities(&entity);
                let more = if name[end..].starts_with("{}") { 2 } else { 0 };
                (end > 0 && letter != entity)
                    .then(|| (1 + end + more, vec![Run::styled(letter, style)]))
            }
            '[' => self.bracket(rest, style),
            '<' => {
                if let Some(end) = rest.strip_prefix("<<").and_then(|r| r.find(">>")) {
                    // A place to link to, which doesn't show.
                    let more = rest[end + 4..].starts_with('>') as usize;
                    return Some((end + 4 + more, Vec::new()));
                }
                let inside = rest[1..].split('>').next()?;
                if is_address(inside) {
                    let run = Run::styled(inside, style);
                    return Some((inside.len() + 2, linked(vec![run], inside)));
                }
                // A date in a plan.
                let dated = inside.get(..5).is_some_and(|d| {
                    d.ends_with('-') && d[..4].bytes().all(|b| b.is_ascii_digit())
                });
                dated.then(|| (inside.len() + 2, vec![Run::styled(inside, style)]))
            }
            'h' | 'f' | 'm' if !last.is_some_and(char::is_alphanumeric) => {
                let to = address(rest)?;
                Some((to.len(), linked(vec![Run::styled(to, style)], to)))
            }
            _ => None,
        }
    }

    fn bracket(&mut self, rest: &str, style: Style) -> Option<(usize, Vec<Run>)> {
        if let Some(inside) = rest.strip_prefix("[[") {
            let end = inside.find("]]")?;
            let (to, said) = match inside[..end].split_once("][") {
                Some((to, said)) => (to, Some(said)),
                None => (&inside[..end], None),
            };
            let len = end + 4;
            let path = to
                .strip_prefix("file:")
                .unwrap_or(to)
                .split("::")
                .next()
                .unwrap_or(to);
            if is_picture(path) && said.is_none_or(is_picture) {
                return Some((len, vec![picture(path, "", None)]));
            }
            let runs = match said {
                Some(said) => self.line(said, style),
                None => {
                    let bare = to.trim_start_matches(['*', '#']);
                    vec![Run::styled(
                        bare.strip_prefix("file:").unwrap_or(bare),
                        style,
                    )]
                }
            };
            // Only Emacs knows where that is.
            if to.starts_with("id:") {
                return Some((len, runs));
            }
            let to = match to.strip_prefix(['*', '#']) {
                Some(place) => format!("#{place}"),
                None if is_address(to) => to.to_owned(),
                None if to.starts_with("file:") || to.contains(['/', '.']) => leads(path),
                None => format!("#{to}"),
            };
            return Some((len, linked(runs, &to)));
        }
        if let Some(inside) = rest.strip_prefix("[fn:") {
            let mut depth = 1;
            let end = inside.char_indices().find_map(|(i, c)| {
                depth += (c == '[') as i32 - (c == ']') as i32;
                (depth == 0).then_some(i)
            })?;
            let (name, text) = match inside[..end].split_once(':') {
                Some((name, text)) => (name, Some(text.to_owned())),
                None => (&inside[..end], None),
            };
            let known = self
                .notes
                .numbers
                .get(name)
                .copied()
                .filter(|_| !name.is_empty());
            let number = match known {
                Some(number) => number,
                None => {
                    let text = text.or_else(|| self.notes.texts.get(name).cloned());
                    self.notes.all.push(Vec::new());
                    let number = self.notes.all.len();
                    self.notes.numbers.insert(name.to_owned(), number);
                    let text = text.unwrap_or_default();
                    let lines: Vec<&str> = text.split('\n').collect();
                    self.notes.all[number - 1] = self.blocks(&lines);
                    number
                }
            };
            return Some((end + 5, vec![noted(number)]));
        }
        None
    }
}

/// `{some words}`, or one word without any.
fn braced(text: &str) -> Option<(&str, usize)> {
    match text.strip_prefix('{') {
        Some(inside) => {
            let end = inside.find('}')?;
            Some((&inside[..end], end + 2))
        }
        // `file_name` is no such thing, and `x^2` is.
        None => {
            let end = text
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(text.len());
            (end > 0 && !text[end..].starts_with(char::is_alphanumeric))
                .then(|| (&text[..end], end))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn org_becomes_markdown() {
        let text = "#+TITLE: The plan\n#+AUTHOR: Ann\n#+FILETAGS: :home:garden:\n#+OPTIONS: toc:nil\n\n\
* TODO [#A] Buy /seeds/ :spring:\n:PROPERTIES:\n:CUSTOM_ID: buy\n:END:\nSCHEDULED: <2026-01-02 Fri>\n\n\
Some *bold*, _under_, +gone+, =a*b= and ~c~; 2*3*4 a/b/c.\nSee [[https://a.b/c][the /web/]], [[#buy]], [[file:other.org::*X][it]], x^2 and H_{2}O.[fn:1]\\\\\nNext.[fn:: At once.]\n\n\
- [X] one\n  more\n  1. first\n  2. second\n- [ ] two\n- name :: what it is\n\n\
#+CAPTION: A lake\n[[./lake.png]]\n\n\
#+begin_src emacs-lisp :results none\n  (a)\n    ,* b\n#+end_src\n\n\
| a | b |\n|---+---|\n| <l> | <r> |\n| 1 | *2* |\n\n: fixed\n:   too\n\n#+begin_quote\nq\n#+end_quote\n# gone\n-----\n\n[fn:1] The note\n  goes on.\n";
        let doc = read(text);
        let made = crate::convert::to_md(&doc, &|p| p.url.clone());
        let wanted = "# The plan\n\n## TODO Buy *seeds* #spring\n\nSCHEDULED: 2026-01-02 Fri\n\n\
Some **bold**, <u>under</u>, ~~gone~~, `a*b` and `c`; 2\\*3\\*4 a/b/c. See [the *web*](https://a.b/c), [buy](#todo-buy-seeds-spring), [it](other.md), x<sup>2</sup> and H<sub>2</sub>O.[^1]\\\nNext.[^2]\n\n";
        assert!(made.starts_with(wanted), "{made}");
        for part in [
            "- [x] one more\n",
            "1. first\n",
            "- **name**: what it is\n",
            "![A lake](./lake.png)\n",
            "```lisp\n(a)\n  * b\n```\n",
            "| 1 | **2** |\n",
            "```\nfixed\n  too\n```\n",
            "> q\n",
            "[^1]: The note goes on.\n",
            "[^2]: At once.\n",
        ] {
            assert!(
                squeezed(&made).contains(&squeezed(part)),
                "{part:?} in {made}"
            );
        }
        assert!(!made.contains("gone\n---") && !made.contains("PROPERTIES"));
        assert_eq!(doc.fields[1], ("tags".into(), "home, garden".into()));
    }
}
