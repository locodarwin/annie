//! What differs between two rows of things, such as the lines of two texts.

use std::ops::Range;

/// Where one has something else than the other.
pub type Hunk = (Range<usize>, Range<usize>);

/// More differences than this aren't told apart: it is all another text then.
const MOST: usize = 1500;

/// The fewest differences that lead from one to the other, in order.
pub fn diff<T: PartialEq>(a: &[T], b: &[T]) -> Vec<Hunk> {
    let front = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let back = a[front..].iter().rev().zip(b[front..].iter().rev());
    let back = back.take_while(|(a, b)| a == b).count();
    let (inner_a, inner_b) = (&a[front..a.len() - back], &b[front..b.len() - back]);
    if inner_a.is_empty() && inner_b.is_empty() {
        return Vec::new();
    }
    let whole = || vec![(front..a.len() - back, front..b.len() - back)];
    if inner_a.is_empty() || inner_b.is_empty() {
        return whole();
    }
    let Some(same) = shared(inner_a, inner_b) else {
        return whole();
    };
    let mut out = Vec::new();
    let (mut x, mut y) = (0, 0);
    for (i, j, len) in same.into_iter().chain([(inner_a.len(), inner_b.len(), 0)]) {
        if i > x || j > y {
            out.push((front + x..front + i, front + y..front + j));
        }
        (x, y) = (i + len, j + len);
    }
    out
}

/// The runs that both have, by the shortest way through the grid of the two (Myers).
fn shared<T: PartialEq>(a: &[T], b: &[T]) -> Option<Vec<(usize, usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let most = (a.len() + b.len()).min(MOST);
    let at = |k: isize| (k + most as isize + 1) as usize;
    // How far down `a` each diagonal got, and what that was before each step.
    let mut far = vec![0isize; 2 * most + 3];
    let mut before: Vec<Vec<isize>> = Vec::new();
    let mut steps = None;
    'found: for d in 0..=most as isize {
        before.push(far[at(-d - 1)..=at(d + 1)].to_vec());
        for k in (-d..=d).step_by(2) {
            let down = k == -d || k != d && far[at(k - 1)] < far[at(k + 1)];
            let mut x = match down {
                true => far[at(k + 1)],
                false => far[at(k - 1)] + 1,
            };
            let mut y = x - k;
            while x < n && y < m && x >= 0 && y >= 0 && a[x as usize] == b[y as usize] {
                (x, y) = (x + 1, y + 1);
            }
            far[at(k)] = x;
            if x >= n && y >= m {
                steps = Some(d);
                break 'found;
            }
        }
    }
    let mut out = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..=steps?).rev() {
        let far = |k: isize| before[d as usize][(k + d + 1) as usize];
        let k = x - y;
        let down = k == -d || k != d && far(k - 1) < far(k + 1);
        let (from_x, from_y) = match (d, down) {
            (0, _) => (0, 0),
            (_, true) => (far(k + 1), far(k + 1) - k - 1),
            (_, false) => (far(k - 1), far(k - 1) - k + 1),
        };
        // After the step itself come the ones that both have.
        let start = match (d, down) {
            (0, _) => 0,
            (_, true) => from_x,
            (_, false) => from_x + 1,
        };
        if x > start {
            out.push((start as usize, (start - k) as usize, (x - start) as usize));
        }
        (x, y) = (from_x, from_y);
    }
    out.reverse();
    Some(out)
}

/// A text's lines, each with its end.
pub fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// A line without the letter that only Windows puts at its end.
pub fn plain(line: &str) -> &str {
    line.strip_suffix("\r\n").map_or(line, |l| &line[..l.len()])
}

/// A text's words and what is between them, and where each starts.
fn words(text: &str) -> (Vec<&str>, Vec<usize>) {
    let mut starts = Vec::new();
    let mut last = None;
    for (at, c) in text.char_indices() {
        let kind = c.is_alphanumeric();
        if !kind || last != Some(true) {
            starts.push(at);
        }
        last = Some(kind);
    }
    starts.push(text.len());
    let words = starts.windows(2).map(|w| &text[w[0]..w[1]]).collect();
    (words, starts)
}

/// The parts of two texts that the other hasn't. Nothing if they have little in common.
pub fn within(a: &str, b: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if a.len() + b.len() > 20_000 {
        return Default::default();
    }
    let ((one, one_at), (two, two_at)) = (words(a), words(b));
    let found = diff(&one, &two);
    let places = |at: &[usize], r: &Range<usize>| at[r.start]..at[r.end];
    let mut out = (Vec::new(), Vec::new());
    for (x, y) in &found {
        out.0.extend((!x.is_empty()).then(|| places(&one_at, x)));
        out.1.extend((!y.is_empty()).then(|| places(&two_at, y)));
    }
    let much = |parts: &[Range<usize>], of: &str| {
        parts.iter().map(Range::len).sum::<usize>() * 3 > of.len() * 2
    };
    match much(&out.0, a) && much(&out.1, b) {
        true => Default::default(),
        false => out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_lead_from_one_to_the_other() {
        let mut seed = 5u64;
        let mut random = |below: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % below
        };
        for _ in 0..3000 {
            let kinds = 2 + random(4);
            let mut row = |most| (0..random(most)).map(|_| random(kinds)).collect::<Vec<_>>();
            let (a, b) = (row(14), row(14));
            let (mut built, mut x) = (Vec::new(), 0);
            for (i, j) in diff(&a, &b) {
                assert!(!i.is_empty() || !j.is_empty());
                built.extend_from_slice(&a[x..i.start]);
                assert_eq!(built.len(), j.start);
                built.extend_from_slice(&b[j]);
                x = i.end;
            }
            built.extend_from_slice(&a[x..]);
            assert_eq!(built, b);
        }
        assert_eq!(diff(b"abcd", b"abxd"), [(2..3, 2..3)]);
        assert_eq!(diff(b"abcabba", b"cbabac").len(), 4);
    }
}
