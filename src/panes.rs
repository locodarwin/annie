//! How a window is divided: panes side by side or one over the other, to any depth.

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Pane(usize),
    /// Side by side if `across`. Each part has its share of the room.
    Split {
        across: bool,
        parts: Vec<(f32, Node)>,
    },
}

impl Node {
    pub fn panes(&self) -> Vec<usize> {
        match self {
            Node::Pane(id) => vec![*id],
            Node::Split { parts, .. } => parts.iter().flat_map(|(_, n)| n.panes()).collect(),
        }
    }

    /// Puts a new pane after one, with half its room.
    pub fn split(&mut self, id: usize, way: bool, new: usize) {
        match self {
            Node::Pane(pane) if *pane == id => {
                *self = Node::Split {
                    across: way,
                    parts: vec![(1., Node::Pane(id)), (1., Node::Pane(new))],
                }
            }
            Node::Pane(_) => {}
            Node::Split { across, parts } => {
                let at = parts.iter().position(|(_, n)| *n == Node::Pane(id));
                if let Some(at) = at.filter(|_| *across == way) {
                    parts[at].0 /= 2.;
                    let half = parts[at].0;
                    return parts.insert(at + 1, (half, Node::Pane(new)));
                }
                parts.iter_mut().for_each(|(_, n)| n.split(id, way, new));
            }
        }
    }

    /// Takes a pane out. A window's last one stays.
    pub fn remove(&mut self, id: usize) {
        let Node::Split { parts, .. } = self else {
            return;
        };
        parts.retain(|(_, n)| *n != Node::Pane(id));
        parts.iter_mut().for_each(|(_, n)| n.remove(id));
        if parts.len() == 1 {
            *self = parts.remove(0).1;
        }
    }

    pub fn even(&mut self) {
        if let Node::Split { parts, .. } = self {
            for (share, node) in parts {
                *share = 1.;
                node.even();
            }
        }
    }

    /// The split at the end of a path of numbers of parts.
    pub fn at(&mut self, path: &[usize]) -> Option<&mut Vec<(f32, Node)>> {
        let Node::Split { parts, .. } = self else {
            return None;
        };
        match path {
            [] => Some(parts),
            [first, rest @ ..] => parts.get_mut(*first)?.1.at(rest),
        }
    }
}
