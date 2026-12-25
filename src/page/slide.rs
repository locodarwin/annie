//! A stretch of a document as one slide.

use super::*;

/// The slides of a document: what is between its rules, or if it has none, each part
/// under a heading of the first two levels.
pub fn slides(text: &str, markdown: &Markdown) -> Vec<Range<usize>> {
    let tops = &markdown.tops;
    let ruled = tops.iter().any(|t| t.block.kind == Kind::Rule);
    let after = |at: usize| text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
    let mut from = 0;
    let mut out = Vec::new();
    for top in tops {
        let starts = match top.block.kind {
            Kind::FrontMatter => {
                from = after(top.start + top.block.src.end);
                continue;
            }
            Kind::Rule if ruled => after(top.start),
            Kind::Heading { level: ..=2, .. } if !ruled => top.start,
            _ => continue,
        };
        out.push(from..top.start.max(from));
        from = starts;
    }
    out.push(from..text.len());
    // One with only comments or definitions in it isn't one.
    let shows = |slide: &Range<usize>| {
        let first = tops.partition_point(|t| t.start < slide.start);
        let mut within = tops[first..].iter().take_while(|t| t.start < slide.end);
        within.any(|top| match &top.block.kind {
            Kind::Definition | Kind::Footnote { .. } => false,
            Kind::Html => {
                let src = &top.block.src;
                let source = &text[top.start + src.start..top.start + src.end];
                !(source.trim_start().starts_with("<!--") && source.trim_end().ends_with("-->"))
            }
            _ => true,
        })
    };
    out.retain(shows);
    out
}

pub struct Slide {
    pub items: Vec<(Rc<Laid>, Point<Pixels>)>,
    /// How large everything in it is.
    pub scale: f32,
}

/// Lays out a slide in an area, as large as it goes.
pub fn lay(set: &Setting, slide: Range<usize>, area: Bounds<Pixels>) -> Slide {
    let mut scale = f32::from(area.size.height / 445.).min(f32::from(area.size.width) / 640.);
    let mut tries = 0;
    loop {
        let made = theme::scaled(scale, || at_scale(set, slide.clone(), area));
        let (items, tall) = made;
        let over = tall / area.size.height;
        if over <= 1. || tries == 7 {
            return Slide { items, scale };
        }
        // Smaller text also has fewer lines.
        scale *= (1. / over).sqrt().clamp(0.55, 0.96);
        tries += 1;
    }
}

fn at_scale(
    set: &Setting,
    slide: Range<usize>,
    area: Bounds<Pixels>,
) -> (Vec<(Rc<Laid>, Point<Pixels>)>, Pixels) {
    let column = area.size.width;
    let set = Setting {
        column,
        folder: set.folder,
        ..*set
    };
    let mode = Mode::Reading;
    let mut all = items(set.text, set.markdown, slide.clone(), mode, false, column);
    all.retain(|item| item.src.start < slide.end.max(slide.start + 1));
    let nothing = |item: &Item| {
        let leaf = item.leaf.as_ref();
        leaf.is_none_or(|l| matches!(l.kind, LeafKind::Blank | LeafKind::Hidden))
    };
    let first = all.iter().position(|i| !nothing(i)).unwrap_or(all.len());
    let last = all
        .iter()
        .rposition(|i| !nothing(i))
        .map_or(first, |i| i + 1);
    let shown = &all[first..last];
    // A heading with hardly more is the title of what follows, and stands in the middle.
    let words = |item: &Item| {
        let leaf = item.leaf.as_ref();
        leaf.is_some_and(|l| {
            let kind = l.block.as_ref().map(|b| &b.kind);
            let plain = matches!(kind, Some(Kind::Paragraph | Kind::Heading { .. }));
            plain && l.kind == LeafKind::Flow && l.markers.is_empty() && !l.quoted
        })
    };
    let count = shown.iter().filter(|i| !nothing(i)).count();
    let heads = shown
        .first()
        .is_some_and(|i| i.sort(set.text) == Sort::Heading);
    let title = heads && count <= 3 && shown.iter().all(|i| nothing(i) || words(i));
    let above = shown
        .first()
        .and_then(|i| i.leaf.as_ref())
        .map_or(0., |l| l.above);
    let mut y = -px(above);
    let mut out = Vec::new();
    for item in shown.iter().take(400) {
        let laid = Rc::new(set.lay(item));
        let x = match title {
            true => (column - laid.width) / 2.,
            false => px(0.),
        };
        let tall = laid.height;
        out.push((laid, point(x.max(px(0.)), y)));
        y += tall;
    }
    let down = ((area.size.height - y) / 2.).max(px(0.));
    for (_, at) in &mut out {
        *at += area.origin + point(px(0.), down);
    }
    (out, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_are_between_rules() {
        let split = |text: &str| -> Vec<String> {
            let all = slides(text, &Markdown::new(text));
            all.into_iter().map(|r| text[r].trim().to_owned()).collect()
        };
        let text = "---\ntitle: x\n---\n\n# One\n\n---\n\n<!-- notes -->\n\n***\n## Two\na\n";
        assert_eq!(split(text), ["# One", "## Two\na"]);
        assert_eq!(
            split("a\n\n# One\nb\n\n### Not\n\n## Two"),
            ["a", "# One\nb\n\n### Not", "## Two"]
        );
        assert!(split("").is_empty());
    }
}
