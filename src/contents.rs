//! A table of contents, which is a list of links between two comments. It is made anew as
//! the file is saved.

use std::collections::HashMap;
use std::ops::Range;

use crate::md::{self, Heading};

const BEGIN: &str = "<!-- contents -->";
const END: &str = "<!-- end of contents -->";

/// The list, with the comments around it.
pub fn made(headings: &[Heading], eol: &str) -> String {
    // The document's title isn't a part of it.
    let first = headings.iter().map(|h| h.level).min().unwrap_or(1);
    let title = headings.iter().filter(|h| h.level == first).count() == 1;
    let title = title && headings.first().is_some_and(|h| h.level == first);
    let listed = &headings[(title && headings.len() > 1) as usize..];
    let mut lines = vec![BEGIN.to_owned(), String::new()];
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut anchors = headings.iter().map(|heading| {
        let anchor = md::anchor(&heading.text);
        let before = seen.entry(anchor.clone()).or_default();
        *before += 1;
        match *before {
            1 => anchor,
            n => format!("{anchor}-{}", n - 1),
        }
    });
    if listed.len() < headings.len() {
        anchors.next();
    }
    // One level in for each heading it is under, whatever levels were left out.
    let mut above: Vec<u8> = Vec::new();
    for (heading, anchor) in listed.iter().zip(anchors) {
        while above.last().is_some_and(|l| *l >= heading.level) {
            above.pop();
        }
        let text = heading.text.replace('\\', "\\\\");
        let text = text.replace('[', "\\[").replace(']', "\\]");
        lines.push(format!("{}- [{text}](#{anchor})", "  ".repeat(above.len())));
        above.push(heading.level);
    }
    if listed.is_empty() {
        lines.pop();
    }
    lines.extend([String::new(), END.to_owned()]);
    lines.join(eol)
}

/// Where a list of contents is, with its comments.
pub fn found(text: &str) -> Option<Range<usize>> {
    let own_line = |at: usize| at == 0 || text[..at].ends_with('\n');
    let start = text.match_indices(BEGIN).find(|(at, _)| own_line(*at))?.0;
    let end = text[start..].match_indices(END);
    let end = end.map(|(at, _)| start + at).find(|at| own_line(*at))?;
    Some(start..end + END.len())
}

/// What to change so that the contents are right, if they aren't.
pub fn renewed(text: &str, headings: &[Heading], eol: &str) -> Option<(Range<usize>, String)> {
    let old = found(text)?;
    let new = made(headings, eol);
    (text[old.clone()] != new).then_some((old, new))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md::Markdown;

    #[test]
    fn the_contents_follow_the_headings() {
        let text = "# Title\n\n<!-- contents -->\nold\n<!-- end of contents -->\n\n\
                    ## One\n\n#### Deep `x`\n\n## One\n\n## [Two]\n";
        let headings = Markdown::new(text).headings(text);
        let (range, new) = renewed(text, &headings, "\n").unwrap();
        assert_eq!(
            new,
            "<!-- contents -->\n\n- [One](#one)\n  - [Deep x](#deep-x)\n- [One](#one-1)\n\
             - [\\[Two\\]](#two)\n\n<!-- end of contents -->"
        );
        let mut text = text.to_owned();
        text.replace_range(range, &new);
        let headings = Markdown::new(&text).headings(&text);
        assert_eq!(renewed(&text, &headings, "\n"), None);
        assert_eq!(
            found("a <!-- contents --> b\n<!-- end of contents -->"),
            None
        );
    }
}
