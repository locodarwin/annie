//! HTML and XML, read as leniently as browsers do, with where everything is in the text.

use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Text(Range<usize>),
    Element(Element),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// In small letters.
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub src: Range<usize>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn get(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    /// The elements in it, without the text between them.
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        elements(&self.children)
    }
}

pub fn elements(nodes: &[Node]) -> impl Iterator<Item = &Element> {
    nodes.iter().filter_map(|n| match n {
        Node::Element(element) => Some(element),
        Node::Text(_) => None,
    })
}

/// A tag by itself.
#[derive(Debug, PartialEq)]
pub struct Tag {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub closes: bool,
    /// `<br/>`.
    pub alone: bool,
    pub len: usize,
}

impl Tag {
    /// The tag that a text begins with.
    pub fn read(text: &str) -> Option<Tag> {
        let bytes = text.as_bytes();
        let mut at = 1;
        let closes = bytes.get(1) == Some(&b'/');
        at += closes as usize;
        if bytes.first() != Some(&b'<') || !bytes.get(at)?.is_ascii_alphabetic() {
            return None;
        }
        let named = |b: &u8| b.is_ascii_whitespace() || matches!(b, b'>' | b'/' | b'=');
        let until = |from: usize| {
            let end = bytes[from..].iter().position(named);
            end.map_or(bytes.len(), |i| from + i)
        };
        let end = until(at);
        let mut tag = Tag {
            name: text[at..end].to_lowercase(),
            attributes: Vec::new(),
            closes,
            alone: false,
            len: 0,
        };
        at = end;
        loop {
            match bytes.get(at)? {
                b'>' => {
                    tag.len = at + 1;
                    return Some(tag);
                }
                b'/' => {
                    tag.alone = bytes.get(at + 1) == Some(&b'>');
                    at += 1;
                }
                b if b.is_ascii_whitespace() || *b == b'=' => at += 1,
                _ => {
                    let end = until(at);
                    let name = text[at..end].to_lowercase();
                    let space = |at: usize| {
                        let more = bytes[at..].iter().take_while(|b| b.is_ascii_whitespace());
                        at + more.count()
                    };
                    at = space(end);
                    let mut value = String::new();
                    if bytes.get(at) == Some(&b'=') {
                        at = space(at + 1);
                        let (from, to) = match bytes.get(at)? {
                            quote @ (b'"' | b'\'') => {
                                let end = text[at + 1..].find(*quote as char)?;
                                (at + 1, at + 1 + end)
                            }
                            _ => {
                                let ends = |b: &u8| b.is_ascii_whitespace() || *b == b'>';
                                let end = bytes[at..].iter().position(ends)?;
                                (at, at + end)
                            }
                        };
                        value = crate::md::entities(&text[from..to]);
                        at = to + matches!(bytes.get(to), Some(b'"' | b'\'')) as usize;
                    }
                    tag.attributes.push((name, value));
                }
            }
        }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }
}

const EMPTY: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// What ends an element that isn't closed, when it comes up in it.
fn ends(open: &str, next: &str) -> bool {
    match open {
        "li" => next == "li",
        "dt" | "dd" => matches!(next, "dt" | "dd"),
        "tr" => matches!(next, "tr" | "tbody" | "tfoot"),
        "td" | "th" => matches!(next, "td" | "th" | "tr" | "tbody" | "tfoot"),
        "thead" | "tbody" => matches!(next, "tbody" | "tfoot"),
        "option" => next == "option",
        "p" => matches!(
            next,
            "p" | "div"
                | "ul"
                | "ol"
                | "dl"
                | "table"
                | "blockquote"
                | "pre"
                | "hr"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "section"
                | "article"
                | "figure"
                | "details"
        ),
        _ => false,
    }
}

pub fn html(text: &str) -> Vec<Node> {
    read(text, true)
}

#[cfg(test)]
pub fn xml(text: &str) -> Vec<Node> {
    read(text, false)
}

fn read(text: &str, html: bool) -> Vec<Node> {
    let mut open: Vec<Element> = Vec::new();
    let mut out: Vec<Node> = Vec::new();
    fn add(open: &mut [Element], out: &mut Vec<Node>, node: Node) {
        match open.last_mut() {
            Some(element) => element.children.push(node),
            None => out.push(node),
        }
    }
    fn close(open: &mut Vec<Element>, out: &mut Vec<Node>, end: usize) {
        if let Some(mut element) = open.pop() {
            element.src.end = end;
            add(open, out, Node::Element(element));
        }
    }
    let (mut at, mut from) = (0, 0);
    while let Some(next) = text[at..].find('<').map(|i| at + i) {
        let rest = &text[next..];
        let skip = |end: &str| rest.find(end).map_or(rest.len(), |i| i + end.len());
        let passed = if rest.starts_with("<!--") {
            skip("-->")
        } else if rest.starts_with("<![CDATA[") {
            // Only XML has these, and its text is as it stands.
            let len = skip("]]>");
            if next > from {
                add(&mut open, &mut out, Node::Text(from..next));
            }
            add(
                &mut open,
                &mut out,
                Node::Text(next + 9..next + len.max(12) - 3),
            );
            (at, from) = (next + len, next + len);
            continue;
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            skip(">")
        } else {
            0
        };
        let tag = Tag::read(rest).filter(|_| passed == 0);
        if passed == 0 && tag.is_none() {
            at = next + 1;
            continue;
        }
        if next > from {
            add(&mut open, &mut out, Node::Text(from..next));
        }
        let Some(tag) = tag else {
            (at, from) = (next + passed, next + passed);
            continue;
        };
        at = next + tag.len;
        if tag.closes {
            if let Some(depth) = open.iter().rposition(|e| e.name == tag.name) {
                while open.len() > depth + 1 {
                    close(&mut open, &mut out, next);
                }
                close(&mut open, &mut out, at);
            }
        } else {
            while html && open.last().is_some_and(|e| ends(&e.name, &tag.name)) {
                close(&mut open, &mut out, next);
            }
            let raw = html && matches!(tag.name.as_str(), "script" | "style");
            let alone = tag.alone || html && EMPTY.contains(&tag.name.as_str());
            if raw {
                let end = format!("</{}", tag.name);
                let rest = &text[at..];
                let found = rest
                    .match_indices('<')
                    .find(|(i, _)| {
                        let here = rest.get(*i..i + end.len());
                        here.is_some_and(|h| h.eq_ignore_ascii_case(&end))
                    })
                    .map_or(rest.len(), |(i, _)| i);
                at += found;
            }
            open.push(Element {
                name: tag.name,
                attributes: tag.attributes,
                src: next..at,
                children: Vec::new(),
            });
            if raw {
                let inside = next + tag.len..at;
                add(&mut open, &mut out, Node::Text(inside));
            } else if alone {
                close(&mut open, &mut out, at);
            }
        }
        from = at;
    }
    if from < text.len() {
        add(&mut open, &mut out, Node::Text(from..text.len()));
    }
    while !open.is_empty() {
        close(&mut open, &mut out, text.len());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str, nodes: &[Node]) -> String {
        let each = nodes.iter().map(|node| match node {
            Node::Text(src) => text[src.clone()].to_owned(),
            Node::Element(e) => format!("({} {})", e.name, shown(text, &e.children)),
        });
        each.collect()
    }

    #[test]
    fn lenient_as_browsers_are() {
        let read = |text: &str| shown(text, &html(text));
        assert_eq!(read("a<b>c<i>d</b>e"), "a(b c(i d))e");
        assert_eq!(read("<ul><li>a<li>b</ul>c < d"), "(ul (li a)(li b))c < d");
        assert_eq!(read("<p>a<br>b<p>c"), "(p a(br )b)(p c)");
        assert_eq!(
            read("<table><tr><td>a<td>b<tr><td>c"),
            "(table (tr (td a)(td b))(tr (td c)))"
        );
        assert_eq!(read("<!-- <b> -->a<script>1<2</script>b"), "a(script 1<2)b");
        let nodes = html("<IMG src='a b.png' Width=20 alt=\"x &amp; y\" hidden>");
        let image = elements(&nodes).next().unwrap();
        assert_eq!(image.get("src"), Some("a b.png"));
        assert_eq!(image.get("width"), Some("20"));
        assert_eq!(image.get("alt"), Some("x & y"));
        assert_eq!(image.get("hidden"), Some(""));
        let text = "<w:t a='1'/><w:p><![CDATA[a<b]]></w:p>";
        assert_eq!(shown(text, &xml(text)), "(w:t )(w:p a<b)");
    }
}
